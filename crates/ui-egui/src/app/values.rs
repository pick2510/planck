//! The right-click menu for copying values (a temperature, readings, measurements, the parameters, the range) and
//! pasting them back, on the picture and on the inspector's Measurements and Parameters cards. Copying runs
//! `edit.copy` and puts its text on the clipboard; pasting runs `edit.paste` with the text planck copied last (or,
//! with Ctrl+V, what the clipboard holds).

use eframe::egui;
use planck_engine::clip;
use planck_thermogram::measure::{Measurement, Shape};
use serde_json::{Value, json};

use super::App;

/// Where the menu was opened.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Place {
    /// On the picture: over a measurement, and over a thermal pixel.
    Image {
        measurement: Option<usize>,
        pixel: Option<(f32, f32)>,
    },
    /// On the Measurements card: on a measurement's row, or elsewhere on the card.
    Measurements(Option<usize>),
    Parameters,
}

/// What was chosen in the menu.
pub(super) enum Chosen {
    /// `edit.copy` with these parameters; `what` for the status bar ("Copied …").
    Copy {
        params: Value,
        what: String,
    },
    Paste,
}

/// What the menu offers, worked out before it is drawn (the inspector draws it while it borrows the document).
pub(super) struct Menu {
    place: Place,
    /// The measurement it is for: index, name, and why it can't be copied (a camera's ellipse).
    measurement: Option<(usize, String, Option<&'static str>)>,
    /// The temperature under the pointer, and where.
    temperature: Option<((f32, f32), String)>,
    /// Why all measurements can't be copied (there are none).
    no_measurements: Option<&'static str>,
    /// What copying all measurements copies, for the status bar: a camera's ellipses are left out.
    all_measurements: String,
    /// Why the parameters can't be copied.
    no_parameters: Option<&'static str>,
    /// What a paste sets ("parameters", …), or why there is nothing to paste.
    paste: Result<&'static str, String>,
}

const ELLIPSE: &str = "The camera's ellipses can't be added to a file, so they can't be pasted";

fn about(i: usize, m: &Measurement) -> (usize, String, Option<&'static str>) {
    (i, m.display_label(), matches!(m.shape, Shape::Ellipse { .. }).then_some(ELLIPSE))
}

impl Menu {
    /// The Measurements card's menu for the row of measurement `i`.
    pub(super) fn for_row(&self, i: usize, m: &Measurement) -> Menu {
        Menu {
            place: Place::Measurements(Some(i)),
            measurement: Some(about(i, m)),
            temperature: None,
            no_measurements: self.no_measurements,
            all_measurements: self.all_measurements.clone(),
            no_parameters: self.no_parameters,
            paste: self.paste.clone(),
        }
    }
}

impl App {
    /// The menu for `place`.
    pub(super) fn values_menu(&self, place: Place) -> Menu {
        let doc = self.session.doc();
        let index = match place {
            Place::Image { measurement, .. } | Place::Measurements(measurement) => measurement,
            Place::Parameters => None,
        };
        let measurement = index.and_then(|i| doc?.measurements.get(i).map(|m| about(i, m)));
        let temperature = match place {
            Place::Image { pixel: Some((x, y)), .. } => self.session.copy_text(clip::CopyWhat::Temperature(x, y)).ok().map(|t| ((x, y), t)),
            _ => None,
        };
        let paste = match self.clipboard.as_ref().and_then(|(_, kind)| *kind) {
            None => Err(format!(
                "Nothing copied yet: copy parameters, measurements or a range first ({} pastes them from the clipboard)",
                super::ribbon::key_label("Mod+V")
            )),
            Some(kind) => {
                let id = match kind {
                    "parameters" => "params.set",
                    "measurements" => "measure.add",
                    _ => "range.set",
                };
                match self.session.disabled_reason(id) {
                    Some(why) => Err(why.to_owned()),
                    None => Ok(kind),
                }
            }
        };
        let (n, ellipses) =
            doc.map_or((0, 0), |d| (d.measurements.len(), d.measurements.iter().filter(|m| matches!(m.shape, Shape::Ellipse { .. })).count()));
        let all_measurements = match ellipses {
            0 => "all measurements".to_owned(),
            e => format!("{} of {n} measurements (the camera's ellipses can't be pasted)", n - e),
        };
        Menu {
            place,
            measurement,
            temperature,
            all_measurements,
            no_measurements: self.session.disabled_reason("measure.remove"),
            no_parameters: self.session.disabled_reason("params.set"),
            paste,
        }
    }

    /// Does what was chosen in the menu.
    pub(super) fn values_chosen(&mut self, chosen: Chosen) {
        match chosen {
            Chosen::Copy { params, what } => {
                if self.run("edit.copy", &params) {
                    self.session.status = format!("Copied {what}");
                }
            }
            Chosen::Paste => {
                if let Some((text, _)) = self.clipboard.clone() {
                    self.run("edit.paste", &json!({ "text": text }));
                }
            }
        }
    }

    /// Pastes text from the clipboard (Ctrl+V); text that is no planck parameters, measurements or range is refused.
    pub(super) fn paste_from_clipboard(&mut self, text: &str) {
        if self.session.doc().is_some() {
            self.run("edit.paste", &json!({ "text": text }));
        }
    }
}

/// Draws the menu; returns what was chosen.
pub(super) fn show(ui: &mut egui::Ui, menu: &Menu) -> Option<Chosen> {
    let mut chosen = None;
    let mut item = |ui: &mut egui::Ui, label: &str, why_not: Option<&str>, hint: &str, pick: &mut dyn FnMut() -> Chosen| {
        let r = ui.add_enabled(why_not.is_none(), egui::Button::new(label));
        let r = if hint.is_empty() { r } else { r.on_hover_text(hint) };
        let r = match why_not {
            Some(why) => r.on_disabled_hover_text(why),
            None => r,
        };
        if r.clicked() {
            chosen = Some(pick());
            ui.close();
        }
    };
    let copy = |what: &str, params: Value| Chosen::Copy { params, what: what.to_owned() };
    const SHEET: &str = "As text for a spreadsheet or a report";
    const AGAIN: &str = "To paste onto this or another image";
    let image = matches!(menu.place, Place::Image { .. });
    if let Some((i, name, why)) = &menu.measurement {
        let i = *i;
        item(ui, &format!("Copy readings of {name}"), None, SHEET, &mut || {
            copy(&format!("readings of {name}"), json!({ "what": "readings", "index": i }))
        });
        item(ui, &format!("Copy {name}"), *why, AGAIN, &mut || copy(name, json!({ "what": "measurements", "index": i })));
        ui.separator();
    }
    if let Some(((x, y), t)) = &menu.temperature {
        let (x, y) = (*x, *y);
        item(ui, &format!("Copy temperature ({t})"), None, "The temperature of the pixel under the pointer", &mut || {
            copy(t, json!({ "what": "temperature", "x": x, "y": y }))
        });
    }
    if image || matches!(menu.place, Place::Measurements(_)) {
        item(ui, "Copy all readings", menu.no_measurements, SHEET, &mut || copy("all readings", json!({ "what": "readings" })));
        item(ui, "Copy all measurements", menu.no_measurements, AGAIN, &mut || copy(&menu.all_measurements, json!({ "what": "measurements" })));
    }
    if image || menu.place == Place::Parameters {
        item(ui, "Copy parameters", menu.no_parameters, AGAIN, &mut || copy("parameters", json!({ "what": "parameters" })));
    }
    if image {
        item(ui, "Copy range", None, "The colour scale's low and high, to paste onto another image", &mut || {
            copy("range", json!({ "what": "range" }))
        });
    }
    ui.separator();
    let (label, why) = match &menu.paste {
        Ok(kind) => (format!("Paste {kind}"), None),
        Err(why) => ("Paste".to_owned(), Some(why.as_str())),
    };
    item(ui, &label, why, "", &mut || Chosen::Paste);
    chosen
}
