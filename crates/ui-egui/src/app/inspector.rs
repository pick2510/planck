//! The inspector: a pane of cards about the open file (image and colour bar, measurements, histogram, parameters,
//! climate, camera, notes). The ribbon holds the controls for the view; the inspector what belongs to the file.

use eframe::egui::{self, Sense, vec2};
use planck_thermogram::Radiometry;
use planck_thermogram::building::Building;
use planck_thermogram::histogram::{self, Histogram};
use planck_thermogram::measure::{self, Measurement, Shape};
use planck_thermogram::threshold::{On, Threshold, Verdict, When};
use planck_thermogram::uncertainty::Uncertainties;
use planck_thermogram::units::Unit;
use serde_json::{Value, json};

use super::scale;
use super::values::{self, Place};
use super::{App, Card, NAME_WIDTH, named, params_change, plus_minus, profile, row, span_symbol, temperature_field, uncertainty_field};
use crate::theme;

/// A card: a collapsible section, open at first; `open` opens it (something in it was asked for). A card hidden
/// on the View tab is left out, unless something in it was asked for.
pub(super) fn card<R>(
    ui: &mut egui::Ui,
    title: &str,
    hidden: &[Card],
    open: bool,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<egui::CollapsingResponse<R>> {
    if !open && hidden.iter().any(|c| c.label() == title) {
        return None;
    }
    let t = theme::tokens(ui.ctx());
    ui.add_space(4.0);
    Some(
        egui::CollapsingHeader::new(egui::RichText::new(title).strong().color(t.accent))
            .id_salt(title)
            .default_open(true)
            .open(open.then_some(true))
            .show(ui, add),
    )
}

impl App {
    pub(super) fn inspector(&mut self, ui: &mut egui::Ui) {
        let tk = theme::tokens(ui.ctx());
        let view = *self.session.view();
        let unit = view.unit;
        let can_add = self.session.disabled_reason("measure.addSpot").is_none();
        let selected = self.selected;
        // Which measurements these are: a selection on another file's, or after an analysis replaced them, is new.
        let measurements_generation = self.session.measurements_generation();
        let focus_params = std::mem::take(&mut self.focus_params);
        let hidden = self.hidden_cards.clone();
        let hidden = hidden.as_slice();
        // The right-click menus, worked out before the document is borrowed; what is chosen is done at the end.
        let card_menu = self.values_menu(Place::Measurements(None));
        let params_menu = self.values_menu(Place::Parameters);
        let mut chosen: Option<values::Chosen> = None;
        self.follow_formulas();
        // On the Report tab, the report's cards first; the image's follow, as they change the page too.
        if self.report_page.open {
            self.report_cards(ui, hidden);
        }
        let Some(doc) = self.session.doc() else { return };
        let t = &doc.t;
        let mut scale_change = None;
        let mut seams = None;

        card(ui, "Image", hidden, false, |ui| {
            egui::Grid::new("image").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                row(ui, "Format", t.format.label());
                row(ui, "Size", &format!("{} × {} px", t.width(), t.height()));
                if let Some(f) = t.panorama_frames() {
                    row(ui, "Frames", &f.names().len().to_string());
                }
                // The picture's: local parameters where measurements have them.
                if let Some(s) = self.session.picture_stats() {
                    row(ui, "Minimum", &unit.format(Some(s.min)));
                    row(ui, "Maximum", &unit.format(Some(s.max)));
                    row(ui, "Mean", &unit.format(Some(s.mean)));
                }
            });
            if t.panorama_frames().is_some() {
                let mut on = self.seams;
                if named(ui.checkbox(&mut on, "Seams"), "Show where the panorama's frames meet").changed() {
                    seams = Some(on);
                }
            } else if planck_thermogram::stitch::is_panorama(t) {
                let why = self.reason("ui.seams").unwrap_or_default();
                named(ui.add_enabled(false, egui::Checkbox::new(&mut false, "Seams")), "Show where the panorama's frames meet")
                    .on_disabled_hover_text(why);
            }
            let look = scale::Look {
                range: view.range,
                auto: view.auto_range,
                climate: (view.climate_range || self.session.climate_span().is_some()).then_some(view.climate_range),
                colours: view.colours,
                breaks: self.session.breaks(),
                placed: self.session.breaks_placed(),
                below: view.below,
                above: view.above,
                isotherm: view.isotherm,
                risk: self.session.shown_risk(),
                // Where each limit lies on the temperature scale: an alarm on fRsi or the difference to the inside
                // air, with the inside climate.
                #[allow(clippy::cast_possible_truncation)] // a limit is below 10⁶ °C
                limits: {
                    let b = self.session.building();
                    doc.thresholds
                        .iter()
                        .filter_map(|a| Some((a.limit_temperature_c(b.as_ref())? as f32, format!("Alarm {}: {}", a.name, planck_engine::thresholds::rule_shown(a, unit)))))
                        .collect()
                },
                analysis: self.session.measurements_generation(),
            };
            match self.session.uncertainty_map_range().filter(|_| view.uncertainty_map) {
                Some((_, hi)) => uncertainty_legend(ui, &view.palette.lut_for(t), hi, unit),
                None => scale_change = scale::show(ui, &view.palette.lut_for(t), &look, unit, self.session.generation()),
            }
        });

        // Measurements (working copy).
        let mut remove: Option<usize> = None;
        // A name typed and confirmed (Enter or clicking elsewhere), or `None` text for Esc (keep the name).
        let mut renamed: Option<(usize, Option<String>)> = None;
        let mut start_rename: Option<(usize, String)> = None;
        let mut select: Option<usize> = None;
        let mut add_spot = false;
        let mut add_box = false;
        let mut add_ellipse = false;
        let mut add_difference = false;
        // A difference's sides picked anew (as `measure.setDifference` takes them), or one to remove.
        let mut set_difference: Option<Value> = None;
        let mut remove_difference: Option<usize> = None;
        let differences = self.session.differences();
        let mut add_formula = false;
        // A formula's name or text typed and confirmed (as `measure.setFormula` takes it), or one to remove.
        let mut set_formula: Option<Value> = None;
        let mut remove_formula: Option<(usize, String)> = None;
        let scope = formula_scope(doc);
        let formula_edit = &mut self.formula_edit;
        let renaming = &mut self.renaming;
        // The alarms, each with its verdict on every measurement; a name being typed for one.
        let alarms = self.session.alarms();
        // What an alarm may check: fRsi with the outside air, the difference to the inside air with the climate.
        let alarm_building = self.session.building();
        let mut add_alarm = false;
        let mut set_alarm: Option<Value> = None;
        let mut remove_alarm: Option<(usize, String)> = None;
        let mut start_alarm_edit: Option<(usize, String)> = None;
        let mut end_alarm_edit = false;
        let alarm_edit = &mut self.alarm_edit;
        let mut set_size: Option<Value> = None;
        let typing = renaming.is_some() || !formula_edit.is_empty() || alarm_edit.is_some();
        let shown = card(ui, "Measurements", hidden, typing, |ui| {
            // One row per measurement at the pane's width: long values are cut (whole on hover) rather than
            // widening the pane, which would re-fit the picture under the pointer while a box is dragged.
            let readings = self.session.readings();
            // Each one's share at risk of mould or condensation, with the inside climate.
            let at_risk = self.session.risk_shares();
            // The measurements' size on the object: each one's, and the field of view and distance it comes from.
            // Worked out only while the card shows (a large polygon's pixel count is not free).
            let sizes = self.session.sizes();
            let scale = self.session.scale();
            let provenances = self.session.provenances();
            for (i, m) in doc.measurements.iter().enumerate() {
                let (reading, budget) = readings.get(i).cloned().unwrap_or_default();
                // Uncertainties given, but a moved parameter leaves a pixel it reads without a temperature both ways.
                let unknown = budget.is_none() && doc.propagation.is_some();
                let pm = |b: Option<&planck_thermogram::uncertainty::Budget>| match b {
                    Some(b) => format!(" {}", plus_minus(b.combined_k, unit)),
                    None if unknown => " ± unknown".to_owned(),
                    None => String::new(),
                };
                // Where it comes from, for the hover text.
                let sources = budget.as_ref().map(|b| {
                    let parts: Vec<String> = b
                        .mean
                        .contributions
                        .iter()
                        .map(|c| format!("{} {}: {}", c.input.label(), c.input.format(c.uncertainty), plus_minus(c.kelvin, unit)))
                        .collect();
                    format!("\nStandard uncertainty (k = 1) propagated from the assumed\n{}", parts.join("\n"))
                });
                // The parameters it is read with and where each comes from, on hover only (the card has no room).
                let read_with = provenances
                    .get(i)
                    .and_then(Option::as_ref)
                    .map(|p| format!("\n{}", planck_engine::provenance::text(p, unit)))
                    .unwrap_or_default();
                // A region's median and standard deviation, on a line below its other statistics.
                let mut spreads = String::new();
                let (short, full) = match (&m.shape, reading) {
                    (_, None) => ("–".to_owned(), "no temperature".to_owned()),
                    (Shape::Spot { .. }, Some(r)) => {
                        let v = format!("{}{}", unit.format(Some(r.mean)), pm(budget.as_ref().map(|b| &b.mean)));
                        (v.clone(), format!("{v}{}", sources.clone().unwrap_or_default()))
                    }
                    (shape, Some(r)) => {
                        let bare = |c: f32| unit.format(Some(c)).trim_end_matches(unit.symbol()).trim_end().to_owned();
                        let mean_pm = budget.as_ref().map(|b| {
                            #[allow(clippy::cast_possible_truncation)] // uncertainties fit f32
                            let v = unit.span_from_celsius(b.mean.combined_k as f32);
                            let d = planck_thermogram::uncertainty::decimals(f64::from(v));
                            format!(" ±{v:.d$}")
                        });
                        let mean_pm = mean_pm.or_else(|| unknown.then(|| " ± unknown".to_owned()));
                        let spread = |k: f32| {
                            let v = unit.span_from_celsius(k);
                            format!("{v:.2}")
                        };
                        let short = format!(
                            "max {}  min {}  mean {}{} {}",
                            bare(r.max),
                            bare(r.min),
                            bare(r.mean),
                            mean_pm.unwrap_or_default(),
                            unit.symbol()
                        );
                        spreads = format!("median {}  σ {} {}", bare(r.median), spread(r.std_dev), unit.symbol());
                        if let Some(p) = at_risk.get(i).copied().flatten() {
                            spreads += &format!("  at risk {p:.0} %");
                        }
                        let full = format!(
                            "max {}{}  min {}{}  mean {}{}{}",
                            unit.format(Some(r.max)),
                            pm(budget.as_ref().map(|b| &b.max)),
                            unit.format(Some(r.min)),
                            pm(budget.as_ref().map(|b| &b.min)),
                            unit.format(Some(r.mean)),
                            pm(budget.as_ref().map(|b| &b.mean)),
                            sources.clone().unwrap_or_default()
                        );
                        let symbol = unit.symbol();
                        let full = format!(
                            "{full}\nmedian {}  5th–95th percentile {} – {}\nstandard deviation {} {symbol}  variance {:.3} {symbol}²\n{} {}",
                            unit.format(Some(r.median)),
                            unit.format(Some(r.p5)),
                            unit.format(Some(r.p95)),
                            spread(r.std_dev),
                            unit.span_from_celsius(r.std_dev).powi(2),
                            r.pixels,
                            if profile::is_path(shape) { "samples" } else { "pixels" }
                        );
                        let full = match shape {
                            Shape::Area { w, h, .. } => format!("{full}\n{} × {} px", w.abs(), h.abs()),
                            Shape::Ellipse { x1, y1, x2, y2 } => format!("{full}\n{} × {} px across", (x2 - x1).abs(), (y2 - y1).abs()),
                            Shape::Polygon { points } => format!("{full}\n{} corners", points.len()),
                            Shape::Line { .. } | Shape::Polyline { .. } => match shape.path().map(|p| measure::path_length(&p)) {
                                Some(len) => format!("{full}\n{len:.1} px long; click to see the profile"),
                                None => full,
                            },
                            _ => full,
                        };
                        (short, full)
                    }
                };
                // The size on the object, for every measurement with a reading (a spot's pixel too).
                let full = match (reading, sizes.get(i)) {
                    (Some(_), Some(Ok(z))) => {
                        let own = if z.scale.distance_from == planck_engine::size::Source::Measurement {
                            format!(" (at its own distance, {} m)", z.scale.distance_m)
                        } else {
                            String::new()
                        };
                        format!("{full}\non the object: {}{own}", planck_engine::size::describe(z, &m.shape))
                    }
                    _ => full,
                };
                let full = format!("{full}{read_with}");
                let one_value = matches!(m.shape, Shape::Spot { .. }) || reading.is_none();
                let editing = renaming.as_mut().filter(|(r, _)| *r == i);
                let is_selected = selected == Some(i);
                let rows = ui.vertical(|ui| {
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
                                    select = Some(i);
                                    start_rename = Some((i, name.clone()));
                                }
                            })
                            .response
                            .rect
                            .width();
                        ui.add_space((NAME_WIDTH - used).max(0.0));
                        // ✕ at the right edge, a spot's value in what is left.
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if named(ui.small_button("✕"), &format!("Remove {name}")).on_hover_text("Remove").clicked() {
                                remove = Some(i);
                            }
                            if let Some((mark, colour, why)) = alarm_mark(&alarms, i, unit, &tk) {
                                named(ui.label(egui::RichText::new(mark).strong().color(colour)), &format!("Alarms of {name}")).on_hover_text(why);
                            }
                            if one_value {
                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                    ui.add(egui::Label::new(&short).truncate()).on_hover_text(&full);
                                });
                            }
                        });
                    });
                    // Statistics get the pane's whole width on lines of their own; a line's or polyline's open its
                    // profile when clicked (as its name does).
                    let path = profile::is_path(&m.shape);
                    if !one_value {
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            let stats = egui::Label::new(egui::RichText::new(&short).size(13.0)).truncate();
                            let stats = ui.add(if path { stats.sense(Sense::click()) } else { stats }).on_hover_text(&full);
                            if path && stats.clicked() {
                                select = Some(i);
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            let line = egui::Label::new(egui::RichText::new(&spreads).size(13.0)).truncate();
                            let line = ui.add(if path { line.sense(Sense::click()) } else { line }).on_hover_text(&full);
                            if path && line.clicked() {
                                select = Some(i);
                            }
                        });
                    }
                });
                rows.response.container_context_menu(|ui| {
                    if let Some(c) = values::show(ui, &card_menu.for_row(i, m)) {
                        chosen = Some(c);
                    }
                });
                if is_selected {
                    let r = rows.response.rect.expand2(vec2(4.0, 1.0));
                    ui.painter().rect_stroke(r, 4.0, egui::Stroke::new(1.0, tk.accent), egui::StrokeKind::Inside);
                }
            }
            if doc.measurements.is_empty() {
                ui.label(egui::RichText::new("No measurements").color(tk.muted));
            }
            // Temperature differences: what they take and their value, then each side to pick anew.
            for (k, (d, value)) in differences.iter().enumerate() {
                let label = d.label(&doc.measurements);
                let shown = difference_text(*value, unit);
                // ✕ and the value at the right, what it takes in the rest (cut, whole on hover).
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if named(ui.small_button("✕"), &format!("Remove the difference {label}")).on_hover_text("Remove").clicked() {
                            remove_difference = Some(k);
                        }
                        ui.label(&shown).on_hover_text(format!("{label}: {shown}"));
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(egui::RichText::new(format!("Δ {label}")).strong()).truncate())
                                .on_hover_text(format!("{label}: {shown}\nThe temperature difference between them"));
                        });
                    });
                });
                // A line per side, the second after "−".
                for (side, t, key, of) in [("first", d.a, "a", "ofA"), ("second", d.b, "b", "ofB")] {
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        ui.add_sized(vec2(10.0, 18.0), egui::Label::new(if side == "second" { "−" } else { "" }));
                        let mut index = t.index;
                        let name = doc.measurements.get(index).map(planck_thermogram::measure::Measurement::display_label).unwrap_or_default();
                        let r = egui::ComboBox::from_id_salt(("difference", k, key)).width(110.0).truncate().selected_text(&name).show_ui(ui, |ui| {
                            for (i, m) in doc.measurements.iter().enumerate() {
                                ui.selectable_value(&mut index, i, m.display_label());
                            }
                        });
                        named(r.response, &format!("The {side} measurement of {label}"));
                        if index != t.index {
                            set_difference = Some(json!({ "index": k, key: index }));
                        }
                        // A spot has one temperature: nothing to pick.
                        if doc.measurements.get(t.index).is_some_and(|m| !matches!(m.shape, Shape::Spot { .. })) {
                            let mut stat = t.stat;
                            let r = egui::ComboBox::from_id_salt(("difference", k, of)).width(64.0).selected_text(stat.id()).show_ui(ui, |ui| {
                                for s in planck_thermogram::difference::Stat::ALL {
                                    ui.selectable_value(&mut stat, s, s.id());
                                }
                            });
                            named(r.response, &format!("What {label} takes of the {side} measurement"));
                            if stat != t.stat {
                                set_difference = Some(json!({ "index": k, of: stat.id() }));
                            }
                        }
                    });
                }
            }
            // Formulas: the name and value, then the formula to type into.
            // Worked out only when the card is open.
            let formulas = self.session.formulas();
            for (k, f) in formulas.iter().enumerate() {
                let value = f.value.map_or_else(|| "–".to_owned(), planck_thermogram::formula::format_value);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if named(ui.small_button("✕"), &format!("Remove the formula {}", f.name))
                            .on_hover_text("Remove (and the formulas below that use it)")
                            .clicked()
                        {
                            remove_formula = Some((k, f.name.clone()));
                        }
                        ui.label(egui::RichText::new(&value).strong()).on_hover_text(format!("{} = {}: {value}", f.name, f.text));
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new("ƒ").strong().italics().color(tk.accent));
                            let width = ui.available_width().min(120.0);
                            if let Some(name) = formula_field(ui, formula_edit, (k, scope), &f.name, FormulaField::Name, &f.name, width, tk.error) {
                                set_formula = Some(json!({ "index": k, "of": f.name, "name": name }));
                            }
                        });
                    });
                });
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    let width = ui.available_width();
                    if let Some(text) = formula_field(ui, formula_edit, (k, scope), &f.name, FormulaField::Text, &f.text, width, tk.error) {
                        set_formula = Some(json!({ "index": k, "of": f.name, "formula": text }));
                    }
                });
            }
            // Alarms: the name and how many measurements cross it, then what it checks, to change.
            for (k, (t, verdicts)) in alarms.iter().enumerate() {
                let count = |want: Verdict| verdicts.iter().filter(|v| **v == Some(want)).count();
                let (crossed, undecided) = (count(Verdict::Crossed), count(Verdict::Undecided));
                let read = verdicts.iter().any(|v| v.is_some_and(|v| !matches!(v, Verdict::NoReading | Verdict::NoClimate)));
                let summary = match (crossed, undecided) {
                    (0, 0) if !read && verdicts.contains(&Some(Verdict::NoClimate)) => "no climate".to_owned(),
                    (0, 0) if !read => "no reading".to_owned(),
                    (0, 0) => "clear".to_owned(),
                    (c, 0) => format!("{c} crossed"),
                    (0, u) => format!("{u} undecided"),
                    (c, u) => format!("{c} crossed, {u} undecided"),
                };
                let colour = if crossed > 0 {
                    tk.error
                } else if undecided > 0 {
                    tk.warn
                } else {
                    tk.muted
                };
                let each: Vec<String> =
                    verdicts.iter().zip(&doc.measurements).filter_map(|(v, m)| v.map(|v| format!("{}: {}", m.display_label(), v.id()))).collect();
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if named(ui.small_button("✕"), &format!("Remove the alarm {}", t.name)).on_hover_text("Remove").clicked() {
                            remove_alarm = Some((k, t.name.clone()));
                        }
                        ui.label(egui::RichText::new(&summary).color(colour)).on_hover_text(each.join("\n"));
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new("⚠").color(tk.warn));
                            match alarm_edit.as_mut().filter(|(i, ..)| *i == k) {
                                Some((_, of, text)) => {
                                    let field = ui.add(
                                        egui::TextEdit::singleline(text)
                                            .char_limit(measure::MAX_LABEL)
                                            .desired_width(ui.available_width().min(120.0))
                                            .id_salt(("alarm name", k)),
                                    );
                                    let field = named(field, &format!("The name of alarm {}", k + 1));
                                    if !field.has_focus() && !field.lost_focus() {
                                        field.request_focus();
                                    }
                                    if field.lost_focus() {
                                        if !ui.input(|i| i.key_pressed(egui::Key::Escape)) && *text != *of {
                                            set_alarm = Some(json!({ "index": k, "alarm": of, "name": text }));
                                        }
                                        end_alarm_edit = true;
                                    }
                                }
                                None => {
                                    let label = ui
                                        .add(egui::Label::new(egui::RichText::new(&t.name).strong()).truncate().sense(Sense::click()))
                                        .on_hover_text(format!("{}\nClick to rename", t.name));
                                    if label.clicked() {
                                        start_alarm_edit = Some((k, t.name.clone()));
                                    }
                                }
                            }
                        });
                    });
                });
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    let mut of = t.of;
                    let r = egui::ComboBox::from_id_salt(("alarm", k, "of")).width(64.0).selected_text(of.id()).show_ui(ui, |ui| {
                        for s in planck_thermogram::difference::Stat::ALL {
                            ui.selectable_value(&mut of, s, s.id());
                        }
                    });
                    named(r.response, &format!("What {} checks", t.name));
                    if of != t.of {
                        set_alarm = Some(json!({ "index": k, "alarm": t.name, "of": of.id() }));
                    }
                    // Its temperature, or with the inside climate its fRsi or difference to the inside air: changed,
                    // the limit is kept where it lies on the temperature scale.
                    if alarm_building.is_some() || t.on != On::Temperature {
                        let mut on = t.on;
                        let r = egui::ComboBox::from_id_salt(("alarm", k, "on")).width(64.0).selected_text(on_label(on)).show_ui(ui, |ui| {
                            // Another needs its climate, and the limit where it lies, so the climate this one needs.
                            let here = t.limit_temperature_c(alarm_building.as_ref()).is_some();
                            for o in On::ALL {
                                let missing = o.missing(alarm_building.as_ref());
                                let why = match missing {
                                    Some(m) => format!("Needs {m}"),
                                    None => format!(
                                        "Needs {} to keep the limit where it lies; or remove the alarm",
                                        t.on.missing(alarm_building.as_ref()).unwrap_or_default()
                                    ),
                                };
                                let can = missing.is_none() && (o == t.on || here);
                                let item = ui.add_enabled(can, egui::Button::selectable(on == o, on_label(o)));
                                if item.on_hover_text(on_hover(o)).on_disabled_hover_text(why).clicked() {
                                    on = o;
                                }
                            }
                        });
                        named(r.response, &format!("What of it {} checks", t.name));
                        if on != t.on {
                            set_alarm = Some(json!({ "index": k, "alarm": t.name, "on": on.id() }));
                        }
                    }
                    let mut when = t.when;
                    let r = egui::ComboBox::from_id_salt(("alarm", k, "when")).width(64.0).selected_text(when.id()).show_ui(ui, |ui| {
                        for w in [When::Above, When::Below] {
                            ui.selectable_value(&mut when, w, w.id());
                        }
                    });
                    named(r.response, &format!("Which side of the limit raises {}", t.name));
                    // In the unit shown: a temperature, fRsi as it is, a difference as a span.
                    let mut limit = match t.on {
                        On::Temperature => unit.from_celsius_f64(t.limit),
                        On::Frsi => t.limit,
                        On::InsideDifference => unit.span_from_celsius_f64(t.limit),
                    };
                    let field = match t.on {
                        On::Temperature => egui::DragValue::new(&mut limit).speed(0.1).max_decimals(2).suffix(format!(" {}", unit.symbol())),
                        On::Frsi => egui::DragValue::new(&mut limit).speed(0.01).max_decimals(3).prefix("fRsi "),
                        On::InsideDifference => {
                            egui::DragValue::new(&mut limit).speed(0.1).max_decimals(2).suffix(if unit == Unit::Fahrenheit { " °F" } else { " K" })
                        }
                    };
                    let r = ui.add(field.update_while_editing(false)).on_hover_text(on_hover(t.on));
                    let r = named(r, &format!("The limit of {}", t.name));
                    if r.changed() {
                        // Back in °C terms, to a billionth: no trace of the unit's conversion is kept.
                        let given = match t.on {
                            On::Temperature => unit.to_celsius_f64(limit),
                            On::Frsi => limit,
                            On::InsideDifference => unit.span_to_celsius_f64(limit),
                        };
                        let c = (given * 1e9).round() / 1e9;
                        set_alarm = Some(json!({ "index": k, "alarm": t.name, when.id(): c }));
                    } else if when != t.when {
                        // The side alone: the limit as it is.
                        set_alarm = Some(json!({ "index": k, "alarm": t.name, when.id(): t.limit }));
                    }
                    let scope = match &t.only {
                        None => "all".to_owned(),
                        Some(o) if o.len() == 1 => {
                            o.first().and_then(|&i| doc.measurements.get(i)).map(measure::Measurement::display_label).unwrap_or_default()
                        }
                        Some(o) => format!("{} measurements", o.len()),
                    };
                    let r = ui.menu_button(scope, |ui| {
                        let mut all = t.only.is_none();
                        if ui.checkbox(&mut all, "All measurements").changed() {
                            let only = if all { Value::Null } else { json!((0..doc.measurements.len()).collect::<Vec<_>>()) };
                            set_alarm = Some(json!({ "index": k, "alarm": t.name, "only": only }));
                        }
                        ui.separator();
                        for (i, m) in doc.measurements.iter().enumerate() {
                            let mut on = t.applies_to(i);
                            let last = t.only.as_ref().is_some_and(|o| o.as_slice() == [i]);
                            let check = ui.add_enabled(!last, egui::Checkbox::new(&mut on, m.display_label()));
                            if check.on_disabled_hover_text("An alarm checks at least one measurement").changed() {
                                let only: Vec<usize> = (0..doc.measurements.len()).filter(|&j| if j == i { on } else { t.applies_to(j) }).collect();
                                set_alarm = Some(json!({ "index": k, "alarm": t.name, "only": only }));
                            }
                        }
                    });
                    named(r.response, &format!("The measurements {} checks", t.name));
                });
            }
            // Size: the field of view and the object distance it is worked out from, each from the file or by hand,
            // and what one pixel covers on the object; or why there is none.
            if !doc.measurements.is_empty() {
                size_line(ui, doc, scale.as_ref(), &mut set_size, &tk);
            }
            ui.horizontal_wrapped(|ui| {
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
                add_ellipse = ui
                    .add_enabled(can_add, egui::Button::new("+ Ellipse"))
                    .on_hover_text(if cfg!(target_os = "macos") {
                        "Add an ellipse in the middle (or Cmd+Shift+drag on the image); drag its outline to move it, a corner of its box to resize it"
                    } else {
                        "Add an ellipse in the middle (or Ctrl+Shift+drag on the image); drag its outline to move it, a corner of its box to resize it"
                    })
                    .on_disabled_hover_text(off)
                    .clicked();
                add_difference = ui
                    .add_enabled(!doc.measurements.is_empty(), egui::Button::new("+ Difference"))
                    .on_hover_text("Add the temperature difference between two measurements (from the selected one), then pick what each side takes")
                    .on_disabled_hover_text("Add a measurement first")
                    .clicked();
                add_formula = ui
                    .add_enabled(!doc.measurements.is_empty(), egui::Button::new("+ Formula"))
                    .on_hover_text("Add a formula (of the selected measurement to start with), then type it: as (Sp1 - reflected) / (Bx1.max - reflected)")
                    .on_disabled_hover_text("Add a measurement first")
                    .clicked();
                add_alarm = ui
                    .add_enabled(!doc.measurements.is_empty(), egui::Button::new("+ Alarm"))
                    .on_hover_text("Add an alarm threshold: a limit that every measurement (or those chosen) is checked against")
                    .on_disabled_hover_text("Add a measurement first")
                    .clicked();
            });
        });
        if let Some(shown) = shown {
            shown.header_response.context_menu(|ui| {
                if let Some(c) = values::show(ui, &card_menu) {
                    chosen = Some(c);
                }
            });
        }

        // How the selected measurement's temperatures are spread (a spot's is one), or the whole image's.
        card(ui, "Histogram", hidden, false, |ui| {
            let of = selected.and_then(|i| doc.measurements.get(i).map(|m| (i, m))).filter(|(_, m)| !matches!(m.shape, Shape::Spot { .. }));
            let what = of.map_or_else(|| "Image".to_owned(), |(_, m)| m.display_label());
            match self.session.histogram(of.map(|(i, _)| i), histogram::DEFAULT_BINS) {
                Some(h) => {
                    let counted = if of.is_some_and(|(_, m)| profile::is_path(&m.shape)) { "samples" } else { "pixels" };
                    ui.label(egui::RichText::new(format!("{what} · {} {}", h.total(), one_or_more(h.total(), counted))).color(tk.muted));
                    histogram_chart(ui, &h, unit, &what, counted);
                }
                None => {
                    ui.label(egui::RichText::new(format!("{what}: no temperature")).color(tk.muted));
                }
            }
        });

        // Measurement parameters, and the uncertainties assumed for them.
        let mut edited: Option<Radiometry> = None;
        let mut u_edited: Option<Uncertainties> = None;
        let u = *self.session.uncertainties();
        let show_u = self.uncertainty_shown();
        let mut reset = false;
        let mut own_edit: Option<Value> = None;
        // A command for the emissivity mask: its id and parameters.
        let mut mask_edit: Option<(&str, Value)> = None;
        // Import an emissivity image (a file dialog or the page's picker, after the frame's drawing).
        let mut import_emissivity = false;
        if let Some(r) = t.metadata.radiometry.filter(|_| t.is_radiometric()) {
            let shown = card(ui, "Parameters", hidden, focus_params, |ui| {
                let mut e = r;
                let mut un = u;
                let span = span_symbol(unit);
                let temp_scale = f64::from(unit.span_from_celsius(1.0));
                egui::Grid::new("params").num_columns(3).spacing([8.0, 4.0]).show(ui, |ui| {
                    if show_u {
                        ui.label("");
                        ui.label("");
                        ui.label(egui::RichText::new("±").color(tk.muted)).on_hover_text(
                            "Standard uncertainties (k = 1) you assume for the parameters. Given any, each temperature shows \
                         the uncertainty propagated from them (± on readings and under the pointer, and the uncertainty \
                         map): an estimate from your assumptions, not the camera's accuracy.",
                        );
                        ui.end_row();
                    }
                    let l = ui.label("Emissivity");
                    ui.add(egui::DragValue::new(&mut e.emissivity).speed(0.005).range(0.01..=1.0).clamp_existing_to_range(false).fixed_decimals(3))
                        .labelled_by(l.id);
                    if show_u && let Some(v) = uncertainty_field(ui, "the emissivity", u.emissivity, 1.0, 0.001, 3, "") {
                        un.emissivity = v;
                    }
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
                        if show_u && let Some(v) = uncertainty_field(ui, "the distance", u.distance_m, 1.0, 0.05, 2, " m") {
                            un.distance_m = v;
                        }
                        ui.end_row();
                    }
                    temperature_field(ui, "Reflected temperature", &mut e.reflected_c, unit);
                    if show_u
                        && let Some(v) = uncertainty_field(ui, "the reflected temperature", u.reflected_k, temp_scale, 0.1, 1, &format!(" {span}"))
                    {
                        un.reflected_k = v;
                    }
                    ui.end_row();
                    if atmosphere {
                        temperature_field(ui, "Air temperature", &mut e.atmosphere_c, unit);
                        if show_u
                            && let Some(v) = uncertainty_field(ui, "the air temperature", u.atmosphere_k, temp_scale, 0.1, 1, &format!(" {span}"))
                        {
                            un.atmosphere_k = v;
                        }
                        ui.end_row();
                        let l = ui.label("Relative humidity");
                        let mut rh = e.humidity * 100.0;
                        if ui
                            .add(
                                egui::DragValue::new(&mut rh)
                                    .speed(0.5)
                                    .range(0.0..=100.0)
                                    .clamp_existing_to_range(false)
                                    .fixed_decimals(0)
                                    .suffix(" %"),
                            )
                            .labelled_by(l.id)
                            .changed()
                        {
                            e.humidity = rh / 100.0;
                        }
                        if show_u && let Some(v) = uncertainty_field(ui, "the relative humidity", u.humidity, 100.0, 0.5, 0, " %") {
                            un.humidity = v;
                        }
                        ui.end_row();
                    }
                    let l = ui.label("Window transmission");
                    ui.add(
                        egui::DragValue::new(&mut e.window_transmission)
                            .speed(0.005)
                            .range(0.01..=1.0)
                            .clamp_existing_to_range(false)
                            .fixed_decimals(3),
                    )
                    .labelled_by(l.id);
                    if show_u && let Some(v) = uncertainty_field(ui, "the window transmission", u.window_transmission, 1.0, 0.001, 3, "") {
                        un.window_transmission = v;
                    }
                    ui.end_row();
                });
                // The selected measurement's own parameters: each one ticked replaces the image's for it.
                ui.separator();
                match selected.and_then(|i| doc.measurements.get(i).map(|m| (i, m))) {
                    Some((i, m)) => {
                        let own = m.parameters.unwrap_or_default();
                        let mut change = serde_json::Map::new();
                        // One line while unused, open for a measurement that has some: decided as it is selected, then
                        // left to the user (ticking or unticking in it doesn't open or close it).
                        let has = m.parameters.is_some();
                        let seen = egui::Id::unique("local parameters selected");
                        let now = Some((measurements_generation, i));
                        let newly = ui.data(|d| d.get_temp::<Option<(u64, usize)>>(seen)) != Some(now);
                        ui.data_mut(|d| d.insert_temp(seen, now));
                        egui::CollapsingHeader::new(format!("Local parameters for {}", m.display_label()))
                            .id_salt("local parameters")
                            .default_open(has)
                            .open(newly.then_some(has))
                            .show(ui, |ui| {
                                egui::Grid::new("own params").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                                    let mut row =
                                        |ui: &mut egui::Ui,
                                         key: &str,
                                         label: &str,
                                         given: Option<f64>,
                                         image: f64,
                                         image_shown: String,
                                         field: &dyn Fn(&mut egui::Ui, &mut f64) -> egui::Response| {
                                            let mut on = given.is_some();
                                            let check = ui.checkbox(&mut on, label).on_hover_text(format!("Off: the image's, {image_shown}"));
                                            let what = format!("Give {} a local {}", m.display_label(), label.to_lowercase());
                                            check.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::CheckBox, true, on, &what));
                                            if check.changed() {
                                                change.insert(key.to_owned(), if on { json!(image) } else { Value::Null });
                                            }
                                            let mut v = given.unwrap_or(image);
                                            ui.add_enabled_ui(given.is_some(), |ui| {
                                                let r = field(ui, &mut v);
                                                let name = format!("Local {} of {}", label.to_lowercase(), m.display_label());
                                                r.widget_info(|| {
                                                    egui::WidgetInfo::labeled(egui::accesskit::Role::SpinButton, given.is_some(), &name)
                                                });
                                                if r.changed() && given.is_some() {
                                                    change.insert(key.to_owned(), json!(v));
                                                }
                                            });
                                            ui.end_row();
                                        };
                                    row(ui, "emissivity", "Emissivity", own.emissivity, r.emissivity, format!("{:.3}", r.emissivity), &|ui, v| {
                                        ui.add(
                                            egui::DragValue::new(v).speed(0.005).range(0.01..=1.0).clamp_existing_to_range(false).fixed_decimals(3),
                                        )
                                    });
                                    if r.models_atmosphere() {
                                        row(ui, "distance", "Distance", own.distance_m, r.distance_m, format!("{:.2} m", r.distance_m), &|ui, v| {
                                            ui.add(
                                                egui::DragValue::new(v)
                                                    .speed(0.05)
                                                    .range(0.0..=10_000.0)
                                                    .clamp_existing_to_range(false)
                                                    .fixed_decimals(2)
                                                    .suffix(" m"),
                                            )
                                        });
                                    }
                                    #[allow(clippy::cast_possible_truncation)] // shown as a temperature is
                                    let reflected_shown = unit.format(Some(r.reflected_c as f32));
                                    row(ui, "reflected", "Reflected temperature", own.reflected_c, r.reflected_c, reflected_shown, &|ui, v| {
                                        // In f64 both ways, so what is typed is saved without f32's noise.
                                        let mut shown = unit.from_celsius_f64(*v);
                                        let r = ui
                                            .add(egui::DragValue::new(&mut shown).speed(0.1).fixed_decimals(1).suffix(format!(" {}", unit.symbol())));
                                        if r.changed() {
                                            *v = unit.to_celsius_f64(shown);
                                        }
                                        r
                                    });
                                });
                            })
                            .header_response
                            .on_hover_text(
                                "Read this measurement with a local emissivity, reflected temperature or distance, for an object \
                                 unlike the rest of the scene. Those not ticked follow the image's.",
                            );
                        if !change.is_empty() {
                            change.insert("index".to_owned(), json!(i));
                            own_edit = Some(Value::Object(change));
                        }
                    }
                    None => {
                        ui.data_mut(|d| d.insert_temp(egui::Id::unique("local parameters selected"), None::<(u64, usize)>));
                        ui.label(egui::RichText::new("Select a measurement to give it local parameters").color(tk.muted).size(11.0));
                    }
                }
                // The emissivity mask: regions read with their own parameters, giving no readings; open while it has any.
                ui.separator();
                let regions = doc.mask.len();
                let image = doc.emissivity.as_deref();
                let title = match (image.is_some(), regions) {
                    (false, 0) => "Emissivity mask".to_owned(),
                    (false, n) => format!("Emissivity mask ({n})"),
                    (true, 0) => "Emissivity mask (image)".to_owned(),
                    (true, n) => format!("Emissivity mask (image + {n})"),
                };
                let any = regions > 0 || image.is_some();
                egui::CollapsingHeader::new(title)
                    // Opens as the first region or an image is added (and closes as the last goes), then is left to
                    // the user.
                    .id_salt(("emissivity mask", any))
                    .default_open(any)
                    .show(ui, |ui| {
                        // The emissivity image, under the regions: what it gives, and its removal.
                        match image {
                            Some(e) => {
                                ui.horizontal(|ui| {
                                    ui.label(format!("Image {}", e.name));
                                    let gone = ui.small_button("✕").on_hover_text("Remove the emissivity image");
                                    gone.widget_info(|| {
                                        egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, "Remove the emissivity image")
                                    });
                                    if gone.clicked() {
                                        mask_edit = Some(("mask.removeEmissivity", json!({})));
                                    }
                                });
                                let range = match e.image.range() {
                                    Some((lo, hi)) if lo == hi => format!("ε {lo:.3}"),
                                    Some((lo, hi)) => format!("ε {lo:.3} – {hi:.3}"),
                                    None => String::new(),
                                };
                                let n = e.image.width.saturating_mul(e.image.height);
                                ui.label(egui::RichText::new(format!("{} of {n} pixels, {range}", e.image.given())).color(tk.muted).size(11.0));
                            }
                            None => {
                                import_emissivity = ui
                                    .button("Import emissivity image…")
                                    .on_hover_text(
                                        "One emissivity per pixel, from a single-band TIFF, a grayscale PNG or a CSV file \
                                             of the image's size; under the mask's regions and the measurements' local \
                                             parameters",
                                    )
                                    .clicked();
                            }
                        }
                        egui::Grid::new("mask").num_columns(3).spacing([8.0, 4.0]).show(ui, |ui| {
                            for (k, m) in doc.mask.iter().enumerate() {
                                let p = m.parameters.unwrap_or_default();
                                ui.label(&m.label);
                                let mut e = p.emissivity.unwrap_or(r.emissivity);
                                let field = ui
                                    .add(egui::DragValue::new(&mut e).speed(0.005).range(0.01..=1.0).clamp_existing_to_range(false).fixed_decimals(3))
                                    .on_hover_text(match p.reflected_c {
                                        #[allow(clippy::cast_possible_truncation)] // shown as a temperature is
                                        Some(c) => format!("Emissivity; reflected temperature {}", unit.format(Some(c as f32))),
                                        None => "Emissivity".to_owned(),
                                    });
                                let name = format!("Emissivity of the mask's {}", m.label);
                                field.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::SpinButton, true, &name));
                                if field.changed() {
                                    mask_edit = Some(("mask.set", json!({ "index": k, "emissivity": e })));
                                }
                                let gone = ui.small_button("✕").on_hover_text(format!("Remove {} from the mask", m.label));
                                let what = format!("Remove {} from the mask", m.label);
                                gone.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, &what));
                                if gone.clicked() {
                                    mask_edit = Some(("mask.remove", json!({ "index": k })));
                                }
                                ui.end_row();
                            }
                        });
                        // From the selected measurement: a box, ellipse or polygon (a magic wand's outline is one).
                        let region = selected
                            .and_then(|i| doc.measurements.get(i).map(|m| (i, m)))
                            .filter(|(_, m)| matches!(m.shape, Shape::Area { .. } | Shape::Ellipse { .. } | Shape::Polygon { .. }));
                        match region {
                            Some((i, m)) => {
                                if ui
                                    .button(format!("Make {} a mask region", m.display_label()))
                                    .on_hover_text(
                                        "The measurement becomes a region of the mask: read with its own emissivity, under the \
                                         measurements' local parameters, with no readings of its own",
                                    )
                                    .clicked()
                                {
                                    mask_edit = Some(("mask.fromMeasurement", json!({ "index": i })));
                                }
                            }
                            None => {
                                ui.label(
                                    egui::RichText::new("Select a box, ellipse or polygon (a magic wand's region too) to make it a mask region")
                                        .color(tk.muted)
                                        .size(11.0),
                                );
                            }
                        }
                    })
                    .header_response
                    .on_hover_text(
                        "Regions of the image read with their own emissivity: the picture, its scale and every measurement \
                         without local parameters read them. A measurement's own local parameters win over the mask.",
                    );
                // Compared number for number: a NaN in a field the file doesn't use is no edit.
                if !e.same(&r) {
                    edited = Some(e);
                }
                if un != u {
                    u_edited = Some(un);
                }
                if let Some(p) = &doc.uncertainty_problem {
                    ui.label(egui::RichText::new(format!("No uncertainties: {p}")).color(tk.warn));
                } else if let Some(p) = &doc.propagation {
                    let given: Vec<String> = p.inputs().iter().map(|(i, u)| format!("{} {}", i.label(), i.format(*u))).collect();
                    ui.label(egui::RichText::new(format!("Propagated from the assumed {}", given.join(", "))).color(tk.muted).size(11.0));
                }
                if doc.file_radiometry.is_some_and(|f| !f.same(&r)) && ui.button("Reset to the file's values").clicked() {
                    reset = true;
                }
            });
            if let Some(shown) = &shown {
                let mut menu = |ui: &mut egui::Ui| {
                    if let Some(c) = values::show(ui, &params_menu) {
                        chosen = Some(c);
                    }
                };
                shown.header_response.context_menu(&mut menu);
                if let Some(body) = &shown.body_response {
                    body.container_context_menu(&mut menu);
                }
            }
            // Asked for from the ribbon: brought into view.
            if let Some(shown) = shown.filter(|_| focus_params) {
                shown.header_response.scroll_to_me(Some(egui::Align::TOP));
            }
        }

        // The inside climate, given by hand: closed until one is given (it is for buildings), then open.
        let mut set_climate: Option<Value> = None;
        let mut set_risk: Option<Value> = None;
        let mut clear_climate = false;
        let mut log_asked = LogAsked::default();
        if !hidden.contains(&Card::Climate) {
            let climate = doc.climate;
            ui.add_space(4.0);
            // One id whether or not a climate is given, so a field keeps its focus as its first edit gives one. Opened
            // as one comes (an edit, Set, a command, a saved analysis), closed as it goes; else left to the user.
            let given = egui::Id::unique("climate card given");
            let was = ui.data(|d| d.get_temp::<bool>(given));
            ui.data_mut(|d| d.insert_temp(given, climate.is_some()));
            let open = match (was, climate.is_some()) {
                (Some(false) | None, true) => Some(true),
                (Some(true), false) => Some(false),
                _ => None,
            };
            egui::CollapsingHeader::new(egui::RichText::new("Climate").strong().color(tk.accent))
                .id_salt("climate")
                .default_open(climate.is_some())
                .open(open)
                .show(ui, |ui| {
                    let out = ClimateOut { set: &mut set_climate, risk: &mut set_risk, clear: &mut clear_climate };
                    climate_card(ui, self.session.building(), self.session.risk_shown(), unit, out, &tk);
                    let log = self.session.sensor_log_info();
                    log_asked = sensor_log_section(ui, log.as_ref(), climate.is_some().then(|| self.session.climate_from()), &tk);
                })
                .header_response
                .on_hover_text(
                    "The inside air for building physics: its dew point, the relative humidity it has at each surface, fRsi with the \
                     outside air, and the surfaces at risk of mould or condensation",
                );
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
            card(ui, "Camera", hidden, false, |ui| {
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
            });
        }
        if !m.notes.is_empty() {
            card(ui, "Notes", hidden, false, |ui| {
                for n in &m.notes {
                    ui.label(egui::RichText::new(n).color(tk.warn));
                }
            });
        }
        ui.add_space(8.0);
        ui.label(egui::RichText::new(doc.path.display().to_string()).color(tk.muted).size(11.0));

        // Apply changes after drawing (the pane borrowed the document), as commands.
        if let Some(on) = seams {
            self.run_ui("ui.seams", &json!({ "on": on }));
        }
        match scale_change {
            Some(scale::Change::Set(low, high)) => {
                self.run("range.set", &json!({ "low": low, "high": high }));
            }
            Some(scale::Change::Fit) => {
                self.run("range.fit", &Value::Null);
            }
            Some(scale::Change::FitClimate) => {
                self.run("range.climate", &Value::Null);
            }
            Some(scale::Change::Transparent(below, above, dragged)) => {
                // A field dragged sends a change every frame: saved once let go.
                self.threshold_drag = dragged;
                self.run("scale.transparent", &json!({ "below": below, "above": above }));
                self.threshold_drag = false;
            }
            // (Not a preference: nothing is saved while a field is dragged, so whether it is doesn't matter.)
            Some(scale::Change::Isotherm(isotherm, _)) => {
                match isotherm {
                    Some(i) => {
                        let [r, g, b] = i.colour;
                        self.run("scale.isotherm", &json!({ "from": i.from, "to": i.to, "colour": format!("#{r:02x}{g:02x}{b:02x}") }))
                    }
                    None => self.run("scale.isotherm", &json!({ "on": false })),
                };
            }
            Some(scale::Change::Colours(n)) => {
                self.run("scale.steps", &json!({ "n": n }));
            }
            Some(scale::Change::Breaks(breaks)) => {
                self.run("scale.breaks", &json!({ "breaks": breaks }));
            }
            Some(scale::Change::Even) => {
                self.run("scale.even", &Value::Null);
            }
            None => {}
        }
        if let Some(c) = chosen {
            self.values_chosen(c);
        }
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
        if let Some(i) = select {
            self.selected = Some(i);
            // A line's or polyline's profile shows when it is picked.
            self.open_profile(i);
        }
        if let Some(start) = start_rename {
            self.renaming = Some(start);
        }
        if end_alarm_edit {
            self.alarm_edit = None;
        }
        // An alarm removed in the frame its name field lost focus goes as it is: the name typed is dropped.
        if let Some((k, _)) = &remove_alarm
            && set_alarm.as_ref().and_then(|p| p.get("index")).and_then(Value::as_u64) == Some(*k as u64)
        {
            set_alarm = None;
        }
        if let Some((k, name)) = start_alarm_edit {
            self.alarm_edit = Some((k, name.clone(), name));
        }
        // A formula removed in the frame its field lost focus goes as it is: what was typed into it is dropped.
        if let Some((k, _)) = &remove_formula
            && set_formula.as_ref().and_then(|p| p.get("index")).and_then(Value::as_u64) == Some(*k as u64)
        {
            set_formula = None;
        }
        // Edits first, by the places they were made at: a removal in the same frame may drop or move the differences
        // and formulas after it.
        if let Some(p) = set_difference {
            self.run("measure.setDifference", &p);
        }
        if let Some(p) = set_alarm {
            self.run("measure.setThreshold", &p);
        }
        if let Some(p) = set_size {
            self.run("size.set", &p);
        }
        if let Some(p) = set_formula {
            // Applied: what was typed goes. Refused: it stays, marked, and the status says why. Either way, only that
            // field's: what other formulas hold as typed stays as it is.
            let index = p.get("index").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok());
            let field = if p.get("name").is_some() { FormulaField::Name } else { FormulaField::Text };
            // Held aside while it runs (what follows each command would drop a field whose formula it finds renamed),
            // then put back: under the new name when it was renamed.
            let (held, others): (Vec<FormulaEdit>, Vec<FormulaEdit>) =
                std::mem::take(&mut self.formula_edit).into_iter().partition(|e| Some(e.index) == index);
            self.formula_edit = others;
            let applied = self.run("measure.setFormula", &p);
            let now = index.and_then(|i| self.session.doc()?.formulas.get(i)).map(|f| f.name.clone());
            for mut e in held {
                if e.field == field {
                    if applied {
                        continue;
                    }
                    e.bad = true;
                }
                if let (true, Some(n)) = (applied, &now) {
                    e.of.clone_from(n);
                }
                self.formula_edit.push(e);
            }
        }
        // A local parameter typed for the measurement at its index before a removal moves those after it.
        if let Some(change) = own_edit {
            self.run("measure.setParameters", &change);
        }
        if let Some(p) = set_climate {
            self.run("climate.set", &p);
        }
        if let Some(p) = set_risk {
            self.run("risk.set", &p);
        }
        if log_asked.load {
            self.load_sensor_log_dialog();
        }
        if log_asked.take {
            self.run("climate.fromLog", &Value::Null);
        }
        if log_asked.remove {
            self.run("climate.removeLog", &Value::Null);
        }
        if clear_climate {
            self.run("climate.clear", &Value::Null);
        }
        if let Some((id, p)) = mask_edit {
            self.run(id, &p);
        }
        if import_emissivity {
            self.import_emissivity_dialog();
        }
        if let Some(i) = remove {
            self.remove_measurement(i);
        }
        if add_difference {
            let from = selected.map_or(Value::Null, |i| json!({ "a": i }));
            self.run("measure.addDifference", &from);
        }
        if let Some(k) = remove_difference {
            self.run("measure.removeDifference", &json!({ "index": k }));
        }
        if add_formula {
            self.run("measure.addFormula", &json!({ "formula": format!("m[{}]", selected.unwrap_or(0)) }));
        }
        if add_alarm {
            self.add_alarm();
        }
        if let Some((k, name)) = remove_alarm {
            if self.alarm_edit.as_ref().is_some_and(|(i, ..)| *i == k) {
                self.alarm_edit = None;
            }
            self.run("measure.removeThreshold", &json!({ "index": k, "alarm": name }));
        }
        if let Some((k, of)) = remove_formula {
            self.formula_edit.retain(|e| e.index != k);
            self.run("measure.removeFormula", &json!({ "index": k, "of": of }));
        }
        if add_spot {
            self.run("measure.addSpot", &Value::Null);
        }
        if add_box {
            self.run("measure.addBox", &Value::Null);
        }
        if add_ellipse {
            self.run("measure.addEllipse", &Value::Null);
        }
        if reset {
            self.run("params.reset", &Value::Null);
        } else if let (Some(new), Some(old)) = (edited, self.session.doc().and_then(|d| d.t.metadata.radiometry)) {
            self.run("params.set", &params_change(&old, &new));
        }
        if let Some(n) = u_edited {
            self.run(
                "params.uncertainty",
                &json!({
                    "emissivity": n.emissivity,
                    "distance": n.distance_m,
                    "reflected": n.reflected_k,
                    "air": n.atmosphere_k,
                    "humidity": n.humidity * 100.0,
                    "window": n.window_transmission,
                    "windowTemperature": n.window_k,
                }),
            );
        }
    }
}

/// The uncertainty map's colours, from no uncertainty to the largest, in place of the temperature scale.
fn uncertainty_legend(ui: &mut egui::Ui, lut: &planck_thermogram::palette::Lut, hi: f32, unit: planck_thermogram::Unit) {
    let tk = theme::tokens(ui.ctx());
    ui.add_space(4.0);
    ui.label(egui::RichText::new("Uncertainty map").strong()).on_hover_text(
        "Each pixel's standard uncertainty (k = 1), propagated from the uncertainties assumed for the parameters \
         (Parameters card). It is an estimate from those assumptions, not the camera's accuracy.",
    );
    let width = ui.available_width().max(60.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 14.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let n = lut.len();
    for (i, c) in lut.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)] // 256 entries
        let (x0, x1) = (rect.left() + rect.width() * i as f32 / n as f32, rect.left() + rect.width() * (i + 1) as f32 / n as f32);
        let r = egui::Rect::from_min_max(egui::pos2(x0, rect.top()), egui::pos2(x1 + 0.5, rect.bottom()));
        painter.rect_filled(r, 0.0, egui::Color32::from_rgb(c[0], c[1], c[2]));
    }
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(super::plus_minus(0.0, unit)).color(tk.muted).size(11.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(super::plus_minus(f64::from(hi), unit)).color(tk.muted).size(11.0));
        });
    });
}

/// A histogram as bars across the pane, the lowest and highest temperature under its ends; a bar's range and count
/// on hover.
fn histogram_chart(ui: &mut egui::Ui, h: &Histogram, unit: planck_thermogram::Unit, what: &str, counted: &str) {
    let tk = theme::tokens(ui.ctx());
    // Clear of the scroll bar at the pane's edge.
    let width = (ui.available_width() - 10.0).max(60.0).min(ui.available_width());
    let (whole, response) = ui.allocate_exact_size(vec2(width, 72.0 + 16.0), Sense::hover());
    let rect = egui::Rect::from_min_size(whole.min, vec2(width, 72.0));
    // Known to screen readers (and the tests) by what it shows.
    let label = format!("Histogram of {what}");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &label));
    let painter = ui.painter_at(whole);
    painter.rect_filled(rect, 2.0, tk.canvas);
    let n = h.counts.len().max(1);
    let most = h.counts.iter().copied().max().unwrap_or(0).max(1);
    #[allow(clippy::cast_precision_loss)] // a few bins and counts shown as heights
    let bar_w = rect.width() / n as f32;
    // Over the bars only, not the temperatures below them.
    let hovered = response.hover_pos().filter(|p| rect.contains(*p)).map(|p| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // within the chart
        let i = ((p.x - rect.left()) / bar_w).floor().max(0.0) as usize;
        i.min(n - 1)
    });
    for (i, &c) in h.counts.iter().enumerate() {
        if c == 0 {
            continue;
        }
        #[allow(clippy::cast_precision_loss)]
        let (x, top) = (rect.left() + bar_w * i as f32, rect.bottom() - (rect.height() - 4.0) * c as f32 / most as f32);
        let bar = egui::Rect::from_min_max(egui::pos2(x + 0.5, top), egui::pos2((x + bar_w - 0.5).max(x + 1.0), rect.bottom()));
        let colour = if hovered == Some(i) { tk.text } else { tk.accent };
        painter.rect_filled(bar, 0.0, colour);
    }
    if let Some(i) = hovered {
        let (a, b) = h.edges(i);
        let c = h.counts.get(i).copied().unwrap_or(0);
        response.on_hover_text(format!("{} – {}\n{c} {}", unit.format(Some(a)), unit.format(Some(b)), one_or_more(c, counted)));
    }
    // The lowest and highest temperature under the chart's ends.
    let font = egui::FontId::proportional(12.0);
    painter.text(egui::pos2(rect.left(), whole.bottom()), egui::Align2::LEFT_BOTTOM, unit.format(Some(h.lo)), font.clone(), tk.muted);
    painter.text(egui::pos2(rect.right(), whole.bottom()), egui::Align2::RIGHT_BOTTOM, unit.format(Some(h.hi)), font, tk.muted);
}

/// "pixels" or "samples" as many as `n` are: without the "s" for one.
fn one_or_more(n: usize, plural: &str) -> &str {
    if n == 1 { plural.strip_suffix('s').unwrap_or(plural) } else { plural }
}

/// Which of a formula's fields is being typed into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FormulaField {
    Name,
    Text,
}

/// A formula's name or text as typed so far (one for each field typed into); `bad` once refused. `of` is the
/// formula's name: a name's edit follows it when formulas above go, and an edit goes with its formula. `scope` is
/// [`formula_scope`] when last seen: a text is dropped once a measurement or formula goes.
#[derive(Debug, Clone)]
pub(crate) struct FormulaEdit {
    index: usize,
    of: String,
    field: FormulaField,
    text: String,
    bad: bool,
    scope: (usize, usize),
}

/// How many measurements and formulas there are: fewer than when a text was typed means one went, and with it what
/// the text's names or places (`m[i]`, `f[i]`) named. Added ones come last, so they move nothing; nothing reorders
/// them, and a new file or analysis drops what was typed.
fn formula_scope(doc: &planck_engine::Doc) -> (usize, usize) {
    (doc.measurements.len(), doc.formulas.len())
}

impl super::App {
    /// What is typed into formulas, kept up with the engine after each command and before the card is drawn: it follows
    /// its formula by name (names are unique among formulas, ignoring case) when those above go, and goes with it, so a
    /// name taken anew never inherits it. A text goes whenever a measurement or formula goes, as what it named may be
    /// gone or another in its place (by place, or by a name given anew); one added or renamed leaves it.
    pub(super) fn follow_formulas(&mut self) {
        if self.formula_edit.is_empty() {
            return;
        }
        let Some(doc) = self.session.doc() else {
            self.formula_edit.clear();
            return;
        };
        let scope = formula_scope(doc);
        self.formula_edit.retain_mut(|e| {
            if e.field == FormulaField::Text && (scope.0 < e.scope.0 || scope.1 < e.scope.1) {
                return false;
            }
            // Counted from here on, so an addition then a removal is still seen.
            e.scope = scope;
            match doc.formulas.iter().position(|f| f.name.to_lowercase() == e.of.to_lowercase()) {
                Some(i) => {
                    e.index = i;
                    true
                }
                None => false,
            }
        });
    }
}

/// A formula's name or text as a field: typed into freely, applied on Enter or a click elsewhere (returned then),
/// put back with Esc. What was typed and refused stays, in `error`'s colour, until changed or put back.
#[allow(clippy::too_many_arguments)]
fn formula_field(
    ui: &mut egui::Ui,
    edits: &mut Vec<FormulaEdit>,
    (index, scope): (usize, (usize, usize)),
    of: &str,
    field: FormulaField,
    current: &str,
    width: f32,
    error: egui::Color32,
) -> Option<String> {
    let at = edits.iter().position(|e| e.index == index && e.field == field);
    let mine = at.and_then(|i| edits.get(i));
    let bad = mine.is_some_and(|e| e.bad);
    let mut text = mine.map_or_else(|| current.to_owned(), |e| e.text.clone());
    let mut te = egui::TextEdit::singleline(&mut text).desired_width(width).id_salt(("formula", index, field == FormulaField::Name));
    if field == FormulaField::Text {
        te = te.font(egui::TextStyle::Monospace);
    }
    if bad {
        te = te.text_color(error);
    }
    let what = if field == FormulaField::Name { "name" } else { "formula" };
    let r = named(ui.add(te), &format!("The {what} of formula {}", index + 1));
    let r = if bad { r.on_hover_text("Refused: see the status bar; Esc puts it back") } else { r.on_hover_text(current) };
    let at = match (r.changed(), at) {
        (true, at) => {
            let typed = FormulaEdit { index, of: of.to_owned(), field, text: text.clone(), bad: false, scope };
            match at.and_then(|i| edits.get_mut(i)) {
                Some(e) => *e = typed,
                None => edits.push(typed),
            }
            at.or(edits.len().checked_sub(1))
        }
        (false, at) => at,
    };
    if r.lost_focus()
        && let Some(i) = at
    {
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) || text == current {
            edits.remove(i);
        } else if edits.get(i).is_some_and(|e| !e.bad) {
            return Some(text);
        }
    }
    None
}

/// A temperature difference as shown, with its sign: `"+3.2 °C"` (a span in the unit, so kelvin and °C alike), `"–"`
/// where there is none.
fn difference_text(v: Option<f32>, unit: planck_thermogram::Unit) -> String {
    match v.filter(|v| v.is_finite()) {
        Some(v) => {
            let v = unit.span_from_celsius(v);
            // Rounding to zero shows "0.0", without a sign.
            if (v * 10.0).round() == 0.0 { format!("0.0 {}", unit.symbol()) } else { format!("{v:+.1} {}", unit.symbol()) }
        }
        None => "–".to_owned(),
    }
}

/// What an alarm's quantity is called in its menu.
fn on_label(on: On) -> &'static str {
    match on {
        On::Temperature => "temperature",
        On::Frsi => "fRsi",
        On::InsideDifference => "− inside air",
    }
}

/// What an alarm's quantity is, on hover.
fn on_hover(on: On) -> &'static str {
    match on {
        On::Temperature => "The statistic's temperature",
        On::Frsi => "Its temperature factor fRsi = (θ − θe) / (θi − θe), with the inside and outside air",
        On::InsideDifference => "Its difference to the inside air, θ − θi: below 0 where the surface is colder",
    }
}

/// Measurement `i`'s mark for the alarms it raises: ▲ for one crossed above, ▼ below (in the error colour), or ? for
/// one undecided (in the warning colour); with what each alarm says of it, for the hover text.
fn alarm_mark(alarms: &[(Threshold, Vec<Option<Verdict>>)], i: usize, unit: Unit, tk: &theme::Tokens) -> Option<(String, egui::Color32, String)> {
    let mut mark = String::new();
    let mut why = Vec::new();
    let mut undecided = false;
    for (t, verdicts) in alarms {
        let Some(v) = verdicts.get(i).copied().flatten() else { continue };
        why.push(format!("{}: {}: {}", t.name, planck_engine::thresholds::rule_shown(t, unit), v.id()));
        match (v, t.when) {
            (Verdict::Crossed, When::Above) if !mark.contains('▲') => mark.insert(0, '▲'),
            (Verdict::Crossed, When::Below) if !mark.contains('▼') => mark.push('▼'),
            (Verdict::Undecided, _) => undecided = true,
            _ => {}
        }
    }
    if !mark.is_empty() {
        Some((mark, tk.error, why.join("\n")))
    } else if undecided {
        Some(("?".to_owned(), tk.warn, why.join("\n")))
    } else {
        None
    }
}

/// The Size line of the Measurements card: the field of view (°) and the object distance (m) to type, where they
/// may be typed, and what one pixel covers on the object, or why there is no size.
fn size_line(
    ui: &mut egui::Ui,
    doc: &planck_engine::Doc,
    scale: Option<&Result<planck_engine::size::Scale, String>>,
    set: &mut Option<Value>,
    tk: &theme::Tokens,
) {
    use planck_engine::size::distance_is_parameter;
    // To `d` decimals at most, trailing zeros dropped (40.97°, 1.5 m); "?" where there is none.
    let unknown = |d: usize| {
        move |v: f64, _: std::ops::RangeInclusive<usize>| {
            if v > 0.0 { format!("{v:.d$}").trim_end_matches('0').trim_end_matches('.').to_owned() } else { "?".to_owned() }
        }
    };
    ui.horizontal_wrapped(|ui| {
        ui.label("Size:");
        let file_fov = doc.t.metadata.field_of_view_deg.map(|v| format!("{v}").parse().unwrap_or(f64::from(v)));
        let mut fov = doc.size.fov_deg.or(file_fov).unwrap_or(0.0);
        // Not clamped as drawn: a value given otherwise (a command, a saved analysis, the file) is shown as it is, never
        // rewritten by being shown.
        let r = ui.add(
            egui::DragValue::new(&mut fov)
                .speed(0.1)
                .range(0.0..=179.99)
                .clamp_existing_to_range(false)
                .max_decimals(2)
                .custom_formatter(unknown(2))
                .suffix("°"),
        );
        let r = named(r, "Field of view").on_hover_text(match (doc.size.fov_deg, file_fov) {
            (Some(_), Some(f)) => format!("The lens's horizontal field of view, given by hand (the file's is {f}°)"),
            (Some(_), None) => "The lens's horizontal field of view, given by hand (the file stores none)".to_owned(),
            (None, Some(_)) => "The lens's horizontal field of view, as the file stores it; drag or type to change it".to_owned(),
            (None, None) => "The file stores no field of view: drag or type the lens's horizontal field of view".to_owned(),
        });
        if r.changed() && fov > 0.0 && fov < 180.0 {
            *set = Some(json!({ "fov": (fov * 1e9).round() / 1e9 }));
        }
        if doc.size.fov_deg.is_some()
            && named(ui.small_button("↺"), "The file's field of view").on_hover_text("Back to the file's field of view").clicked()
        {
            *set = Some(json!({ "fov": null }));
        }
        let stored = doc.t.metadata.radiometry.map(|r| r.distance_m);
        if distance_is_parameter(doc) {
            let d = stored.map_or_else(|| "?".to_owned(), |d| format!("{d} m"));
            named(ui.label(format!("at {d}")), "Object distance").on_hover_text(
                "The object distance is one of this file's parameters: set it in Parameters (a measurement's own distance is its own)",
            );
        } else {
            ui.label("at");
            let mut d = doc.size.distance_m.or(stored).unwrap_or(0.0);
            let r = ui.add(
                egui::DragValue::new(&mut d)
                    .speed(0.01)
                    .range(0.0..=999_999.0)
                    .clamp_existing_to_range(false)
                    .max_decimals(3)
                    .custom_formatter(unknown(3))
                    .suffix(" m"),
            );
            let r = named(r, "Object distance").on_hover_text(match (doc.size.distance_m, stored) {
                (Some(_), Some(f)) => format!("The distance to the object, given by hand (the file's is {f} m)"),
                (Some(_), None) => "The distance to the object, given by hand (the file stores none)".to_owned(),
                (None, Some(_)) => "The distance to the object, as the file stores it; drag or type to change it".to_owned(),
                (None, None) => "The file stores no object distance: drag or type it".to_owned(),
            });
            if r.changed() && d > 0.0 && d < planck_thermogram::size::MAX_DISTANCE_M {
                *set = Some(json!({ "distance": (d * 1e9).round() / 1e9 }));
            }
            if doc.size.distance_m.is_some()
                && named(ui.small_button("↺"), "The file's distance").on_hover_text("Back to the file's distance").clicked()
            {
                *set = Some(json!({ "distance": null }));
            }
        }
        match scale {
            Some(Ok(s)) => {
                ui.label(format!("1 px = {}", planck_thermogram::size::format_length(s.pixel_m))).on_hover_text(format!(
                    "One pixel covers {} on an object facing the camera {} m away (distance: {}; field of view {}°: {})",
                    planck_thermogram::size::format_length(s.pixel_m),
                    s.distance_m,
                    s.distance_from.id(),
                    s.fov_deg,
                    s.fov_from.id()
                ));
            }
            Some(Err(e)) => {
                ui.label(egui::RichText::new("no size").color(tk.muted)).on_hover_text(e);
            }
            None => {}
        }
    });
}

/// What the Climate card's sensor log asks for: Load sensor log… (`climate.loadLog`, through the window choosing its
/// columns), `climate.fromLog` or `climate.removeLog`.
#[derive(Default)]
struct LogAsked {
    load: bool,
    take: bool,
    remove: bool,
}

/// The Climate card's sensor log: Load sensor log… without one; with one, its name, readings and span, Take climate
/// and remove. With a climate (`from`: `Some`), where it came from.
fn sensor_log_section(ui: &mut egui::Ui, log: Option<&planck_engine::sensors::LogInfo>, from: Option<Option<&str>>, tk: &theme::Tokens) -> LogAsked {
    let mut asked = LogAsked::default();
    ui.add_space(6.0);
    if let Some(from) = from {
        let text = from.map_or_else(|| "Given by hand".to_owned(), |f| format!("From {f}"));
        ui.label(egui::RichText::new(text).color(tk.muted).size(11.0)).on_hover_text("Where this file's climate came from");
    }
    match log {
        None => {
            ui.horizontal(|ui| {
                asked.load = named(ui.button("Load sensor log…"), "Load sensor log…")
                    .on_hover_text("A data logger's CSV of the inside and outside air: each file takes the climate at its capture time")
                    .clicked();
            });
        }
        Some(l) => {
            ui.horizontal(|ui| {
                let r = ui.label(egui::RichText::new(format!("Sensor log {}", l.name)).strong());
                if let Some(p) = &l.path {
                    r.on_hover_text(p.display().to_string());
                }
                if named(ui.small_button("✕"), "Remove the sensor log")
                    .on_hover_text("Remove the sensor log (the climates taken from it stay)")
                    .clicked()
                {
                    asked.remove = true;
                }
            });
            let outside = if l.has_outside { ", with the outside air" } else { "" };
            ui.label(egui::RichText::new(format!("{} readings{outside}, {} to {}", l.readings, l.first, l.last)).color(tk.muted).size(11.0));
            ui.horizontal(|ui| {
                asked.take = named(ui.button("Take climate"), "Take the climate from the sensor log")
                    .on_hover_text("This file's climate from the log at its capture time, in place of the one it has")
                    .clicked();
                asked.load =
                    named(ui.button("Load another…"), "Load another sensor log").on_hover_text("Load another sensor log in its place").clicked();
            });
        }
    }
    asked
}

/// What the Climate card asks for: `climate.set`'s parameters, `risk.set`'s, or `climate.clear`.
struct ClimateOut<'a> {
    set: &'a mut Option<Value>,
    risk: &'a mut Option<Value>,
    clear: &'a mut bool,
}

/// The Climate card: the inside air's temperature and relative humidity (%), each a field, and the dew point. Given
/// both at once. Without one, the fields start at 20 °C and 50 %: a field changed, or Set, gives what they show. With
/// one, the outside air's temperature (for fRsi), and when a surface is at risk of mould or condensation: whether those
/// are shown, the surface humidity limit, an fRsi limit, and the critical temperature they give.
fn climate_card(ui: &mut egui::Ui, building: Option<Building>, show: bool, unit: Unit, out: ClimateOut<'_>, tk: &theme::Tokens) {
    use planck_thermogram::humidity::{HIGHEST_C, LOWEST_C};
    let climate = building.map(|b| b.climate);
    let (air_c, mut rh) = climate.map_or((20.0, 50.0), |c| (c.air_c, c.humidity_pct));
    let outside_c = building.and_then(|b| b.outside_c);
    // In the unit shown; given in °C.
    let mut air = unit.from_celsius_f64(air_c);
    let range = unit.from_celsius_f64(LOWEST_C)..=unit.from_celsius_f64(HIGHEST_C);
    let round = |v: f64| (v * 1e6).round() / 1e6;
    // What the fields show, in °C and %, if it is a climate.
    let valid = |air: f64, rh: f64| {
        ((LOWEST_C..=HIGHEST_C).contains(&air) && rh > 0.0 && rh <= 100.0).then(|| json!({ "air": round(air), "humidity": round(rh) }))
    };
    let shown = egui::Grid::new("climate").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
        ui.label("Inside air");
        // Typed, a value is given once the edit ends (Enter, or the field left), not at each key: "21" doesn't pass
        // through 2 °C (which the outside temperature may be too warm for).
        let r = ui.add(
            egui::DragValue::new(&mut air)
                .speed(0.1)
                .range(range.clone())
                .clamp_existing_to_range(false)
                .max_decimals(2)
                .update_while_editing(false)
                .suffix(format!(" {}", unit.symbol())),
        );
        let r = named(r, "Inside air temperature").on_hover_text(format!(
            "The inside air's temperature (from {} to {}, the dew point formula's range)",
            unit.format(Some(-40.0)),
            unit.format(Some(50.0))
        ));
        let air = unit.to_celsius_f64(air);
        let changed_air = r.changed();
        ui.end_row();
        ui.label("Humidity");
        let r = ui.add(
            egui::DragValue::new(&mut rh)
                .speed(0.5)
                .range(1.0..=100.0)
                .clamp_existing_to_range(false)
                .max_decimals(1)
                .update_while_editing(false)
                .suffix(" %"),
        );
        let r = named(r, "Inside relative humidity").on_hover_text("The inside air's relative humidity, %");
        let shown = valid(air, rh);
        // The outside temperature kept as it is: an inside air it no longer fits is refused, saying why, never
        // taken as a reason to let it go.
        if (changed_air || r.changed())
            && let Some(v) = &shown
        {
            *out.set = Some(v.clone());
        }
        ui.end_row();
        // The outside air: only with an inside climate, off until switched on.
        if let Some(c) = climate {
            ui.label("Outside air");
            ui.horizontal(|ui| {
                let mut on = outside_c.is_some();
                // Switched on 10 K below the inside air (at most 0 °C): there must be room for it in the range.
                let room = c.air_c - planck_thermogram::building::MIN_DIFFERENCE_K >= LOWEST_C;
                if named(ui.add_enabled(room || on, egui::Checkbox::new(&mut on, "")), "Give the outside air temperature")
                    .on_hover_text("The outside air's temperature, for each surface's temperature factor fRsi")
                    .changed()
                {
                    // Switched on at 0 °C, or below the inside air's where that is colder.
                    let e = on.then(|| 0.0_f64.min(c.air_c - 10.0).max(LOWEST_C).min(c.air_c - planck_thermogram::building::MIN_DIFFERENCE_K));
                    *out.set = Some(json!({ "air": c.air_c, "humidity": c.humidity_pct, "outside": e }));
                }
                if let Some(e) = outside_c {
                    let mut v = unit.from_celsius_f64(e);
                    let r = ui.add(
                        egui::DragValue::new(&mut v)
                            .speed(0.1)
                            .range(range.clone())
                            .clamp_existing_to_range(false)
                            .max_decimals(2)
                            .update_while_editing(false)
                            .suffix(format!(" {}", unit.symbol())),
                    );
                    let r = named(r, "Outside air temperature").on_hover_text("The outside air's temperature, at least 1 K below the inside air's");
                    let e = unit.to_celsius_f64(v);
                    // One too warm for the inside air is refused by the command, saying why.
                    if r.changed() {
                        *out.set = Some(json!({ "air": c.air_c, "humidity": c.humidity_pct, "outside": round(e) }));
                    }
                }
            });
            ui.end_row();
        }
        shown
    });
    let Some(b) = building else {
        ui.horizontal(|ui| {
            let given = ui.add_enabled(shown.inner.is_some(), egui::Button::new("Set")).on_hover_text("Give the inside air as the fields show it");
            if named(given, "Set the inside climate").clicked() {
                *out.set = shown.inner.clone();
            }
            ui.label(egui::RichText::new("the inside air, to see the dew point and each surface's humidity").color(tk.muted).size(11.0));
        });
        return;
    };
    let c = b.climate;
    ui.horizontal(|ui| {
        let text = match c.dew_point_c() {
            #[allow(clippy::cast_possible_truncation)] // shown as a temperature is
            Some(d) => format!("Dew point {}", unit.format(Some(d as f32))),
            None => planck_engine::climate::dew_point_text(&c).replacen("dew point", "Dew point", 1),
        };
        ui.label(text);
        if named(ui.small_button("✕"), "Remove the inside climate").on_hover_text("Remove the inside climate").clicked() {
            *out.clear = true;
        }
    });
    if let Some(f) = b.frsi_min() {
        ui.label(format!("Minimum fRsi {f:.2}")).on_hover_text(format!(
            "The fRsi of a surface at the humidity limit ({} %) with these inside and outside temperatures: as EN ISO 13788 \
             works out its minimum fRsi (there with monthly means and 80 % for mould); an indicator for this thermogram, not \
             that standard's assessment",
            b.limits.humidity_pct
        ));
    }
    // When a surface is at risk.
    ui.add_space(4.0);
    let mut on = show;
    let r = ui.horizontal(|ui| {
        let r = named(ui.checkbox(&mut on, "Show surfaces at risk"), "Show the surfaces at risk");
        let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
        let [cr, cg, cb] = planck_thermogram::palette::RISK_COLOUR;
        ui.painter().rect_filled(dot, 2.0, egui::Color32::from_rgb(cr, cg, cb));
        r
    });
    if r.inner.on_hover_text("Mark the surfaces at or below the critical temperature on the picture, in cyan").changed() {
        *out.risk = Some(json!({ "show": on }));
    }
    egui::Grid::new("risk").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
        ui.label("Humidity limit");
        let mut h = b.limits.humidity_pct;
        let r = ui.add(
            egui::DragValue::new(&mut h)
                .speed(0.5)
                .range(50.0..=100.0)
                .clamp_existing_to_range(false)
                .max_decimals(1)
                .update_while_editing(false)
                .suffix(" %"),
        );
        if named(r, "Surface humidity limit")
            .on_hover_text(
                "A surface where the inside air reaches this relative humidity is at risk: 80 % is EN ISO 13788's for mould, 100 % the dew point",
            )
            .changed()
        {
            *out.risk = Some(json!({ "humidity": round(h) }));
        }
        ui.end_row();
        ui.label("fRsi limit");
        ui.horizontal(|ui| {
            let mut on = b.limits.frsi.is_some();
            // Given only with the outside air; one given stays removable without it.
            let r = ui.add_enabled(outside_c.is_some() || on, egui::Checkbox::new(&mut on, ""));
            if named(r, "Give an fRsi limit")
                .on_hover_text("A surface whose fRsi is at or below this is at risk too (needs the outside air)")
                .changed()
            {
                *out.risk = Some(json!({ "frsi": on.then_some(0.7) }));
            }
            if let Some(mut f) = b.limits.frsi {
                let r = ui.add_enabled(
                    outside_c.is_some(),
                    egui::DragValue::new(&mut f)
                        .speed(0.005)
                        .range(0.01..=0.99)
                        .clamp_existing_to_range(false)
                        .max_decimals(3)
                        .update_while_editing(false),
                );
                if named(r, "fRsi limit").changed() {
                    *out.risk = Some(json!({ "frsi": round(f) }));
                }
            }
        });
        ui.end_row();
    });
    let text = match b.critical_c() {
        #[allow(clippy::cast_possible_truncation)] // shown as a temperature is
        Some(t) => format!("At risk at or below {} ({})", unit.format(Some(t as f32)), planck_engine::climate::criteria_text(&b)),
        None => "No surface temperature is at risk with these limits".to_owned(),
    };
    ui.label(text);
    ui.label(
        egui::RichText::new(
            "The surface humidity and fRsi under the pointer are shown in the status bar, each measurement's share at risk in its \
             row; formulas read dewPoint, outsideAir, .surfaceRh, .frsi and .atRisk",
        )
        .color(tk.muted)
        .size(11.0),
    );
}

impl App {
    /// Adds an alarm checking every measurement, above the picture's hottest temperature to start with (so the
    /// temperatures shown start clear, local parameters included), to be set in the Measurements card.
    pub(super) fn add_alarm(&mut self) {
        // Above the picture's hottest (local parameters where measurements have them), so it starts clear.
        let limit = self.session.picture_stats().map_or(100.0, |s| f64::from(s.max).ceil() + 1.0);
        self.run("measure.addThreshold", &json!({ "above": limit }));
    }
}
