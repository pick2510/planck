//! Loading a sensor log (`climate.loadLog`): a data logger's CSV picked (the desktop's file dialog, or in a browser
//! the page's picker), then a window naming its columns from its first line, how far apart the readings around a
//! capture time may be, and the logger clock's offset.

use eframe::egui;
use serde_json::{Value, json};

use super::{App, named};

/// The window choosing how a log picked is read: its first line's fields to choose the columns from, and the
/// choices. Columns are given to the command by number (from 1), which also reads a log without a header.
pub(super) struct LogDialog {
    name: String,
    /// The file on the desktop; `None` in a browser, which keeps the bytes instead.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    path: Option<std::path::PathBuf>,
    bytes: Option<Vec<u8>>,
    first_line: Vec<String>,
    /// The first line's bytes as the window read them: the file read again must start with them, whatever the
    /// encoding the rest of it makes the line read in.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    first_raw: Vec<u8>,
    time: usize,
    air: usize,
    humidity: usize,
    /// `None`: the log has no outside temperature.
    outside: Option<usize>,
    max_gap_min: f64,
    offset_min: f64,
}

impl LogDialog {
    fn new(name: String, path: Option<std::path::PathBuf>, bytes: Option<Vec<u8>>, first_line: Vec<String>, first_raw: Vec<u8>) -> LogDialog {
        let (time, air, humidity, outside) = guess(&first_line);
        LogDialog {
            name,
            path,
            bytes,
            first_raw,
            time,
            air,
            humidity,
            outside,
            first_line,
            max_gap_min: planck_engine::sensors::DEFAULT_MAX_GAP_MIN,
            offset_min: 0.0,
        }
    }

    /// `climate.loadLog`'s parameters, without the path.
    fn params(&self) -> Value {
        json!({
            "time": self.column(self.time),
            "air": self.column(self.air),
            "humidity": self.column(self.humidity),
            "outside": self.outside.map(|i| self.column(i)),
            "maxGap": self.max_gap_min,
            "offset": self.offset_min,
        })
    }

    /// A column as the command takes it: by its header, where the first line is one and names it alone in ASCII, so the
    /// file read again (on the desktop, after the window) is read as chosen or refused if its columns moved;
    /// else by its number.
    fn column(&self, i: usize) -> Value {
        let text = self.first_line.get(i).map_or("", |t| t.trim());
        let unique = self.first_line.iter().filter(|h| h.trim().eq_ignore_ascii_case(text)).count() == 1;
        // ASCII only: read as UTF-8 or as Latin-1 (decided by the whole file, which the window hasn't all of), the
        // same text.
        let named = self.is_header() && unique && text.is_ascii() && text.chars().any(|c| c.is_ascii_alphabetic());
        if named { json!(text) } else { json!(i + 1) }
    }

    /// The first line is a header, not a reading: none of its fields is a number (a reading has its temperatures).
    fn is_header(&self) -> bool {
        !self.first_line.iter().any(|f| f.trim().replace(',', ".").parse::<f64>().is_ok_and(f64::is_finite))
    }

    /// A column as the choices show it: its number and its first line's text.
    fn label(&self, i: usize) -> String {
        let text = self.first_line.get(i).map_or("", String::as_str);
        let text: String = text.chars().take(32).collect();
        format!("{}: {text}", i + 1)
    }
}

/// The columns as the first line's words suggest: the time, the inside air, the humidity, and the outside air only
/// where a header names it (else none: a fourth column may be a dew point or a battery). Without such words, the
/// order loggers write most often: the time, the temperature, the humidity.
fn guess(first_line: &[String]) -> (usize, usize, usize, Option<usize>) {
    let lower: Vec<String> = first_line.iter().map(|h| h.to_lowercase()).collect();
    let find = |words: &[&str], taken: &[usize]| {
        lower.iter().enumerate().find(|(i, h)| !taken.contains(i) && words.iter().any(|w| h.contains(w))).map(|(i, _)| i)
    };
    let time = find(&["time", "zeit", "date", "datum", "uhr"], &[]).unwrap_or(0);
    let outside = find(&["outside", "outdoor", "aussen", "außen", "extern"], &[time]);
    let mut taken = vec![time];
    taken.extend(outside);
    let humidity = find(&["humid", "feucht", "rh", "%"], &taken);
    taken.extend(humidity);
    let air = find(&["temp", "°c", "[c]"], &taken);
    taken.extend(air);
    // The rest in order, for what no word named.
    let mut rest = (0..lower.len()).filter(|i| !taken.contains(i));
    let air = air.or_else(|| rest.next()).unwrap_or(0);
    let humidity = humidity.or_else(|| rest.next()).unwrap_or(0);
    (time, air, humidity, outside)
}

impl App {
    /// Asks for a sensor log (`climate.loadLog`): a file dialog, or in a browser the page's picker
    /// ([`App::take_sensor_log_request`], then [`App::sensor_log_picked`]); then the window choosing its columns.
    pub(super) fn load_sensor_log_dialog(&mut self) {
        if self.browser {
            self.sensor_log_requested = true;
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            self.load_sensor_log_dialog_native();
        }
    }

    /// In a browser: a sensor log was asked for since the last call (the page then shows its file picker).
    pub fn take_sensor_log_request(&mut self) -> bool {
        std::mem::take(&mut self.sensor_log_requested)
    }

    /// In a browser: the sensor log the page's picker read; the window choosing its columns opens. `false`: it
    /// can't be a log (the status says why).
    pub fn sensor_log_picked(&mut self, name: &str, bytes: Vec<u8>) -> bool {
        self.choose_log_columns(name.to_owned(), None, bytes)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn load_sensor_log_dialog_native(&mut self) {
        let mut dialog = rfd::FileDialog::new().add_filter("Sensor log (CSV)", &["csv", "txt", "tsv", "CSV", "TXT", "TSV"]);
        if let Some(dir) = self.session.doc().and_then(|d| d.path.parent()) {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.pick_file() else { return };
        // Its first line only, to choose the columns from; the command reads it whole.
        match read_start(&path) {
            Ok(bytes) => {
                self.choose_log_columns(planck_engine::file_name(&path), Some(path), bytes);
            }
            Err(e) => self.session.status = format!("error: {e}"),
        }
    }

    /// Opens the window choosing the columns of the log `name`: kept as `path` on the desktop, as its bytes in a
    /// browser. `false`: it can't be a log (the status says why).
    pub(super) fn choose_log_columns(&mut self, name: String, path: Option<std::path::PathBuf>, bytes: Vec<u8>) -> bool {
        match planck_thermogram::sensors::first_line(&bytes) {
            Ok(first) if first.len() >= 3 => {
                let raw = first_raw(&bytes).to_vec();
                let keep = path.is_none().then_some(bytes);
                self.log_dialog = Some(LogDialog::new(name, path, keep, first, raw));
                true
            }
            Ok(first) => {
                self.session.status =
                    format!("error: {name}: its first line has {} fields; a log needs a time, a temperature and a humidity", first.len());
                false
            }
            Err(e) => {
                self.session.status = format!("error: {name}: {e}");
                false
            }
        }
    }

    /// The window choosing how a log picked is read, while one is.
    pub(super) fn sensor_log_window(&mut self, ctx: &egui::Context) {
        let Some(d) = self.log_dialog.as_mut() else { return };
        let mut open = true;
        let mut load = false;
        let mut cancel = false;
        egui::Window::new(format!("Sensor log {}", d.name)).open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            ui.label("Which of its columns holds what, as its first line reads:");
            ui.add_space(4.0);
            egui::Grid::new("sensor log columns").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                let labels: Vec<String> = (0..d.first_line.len()).map(|k| d.label(k)).collect();
                let pick = |ui: &mut egui::Ui, what: &str, hover: &str, i: &mut usize| {
                    ui.label(what);
                    let r = egui::ComboBox::from_id_salt(("sensor log", what))
                        .selected_text(labels.get(*i).cloned().unwrap_or_default())
                        .width(220.0)
                        .show_ui(ui, |ui| {
                            for (k, text) in labels.iter().enumerate() {
                                ui.selectable_value(i, k, text);
                            }
                        })
                        .response;
                    named(r, &format!("Column of the {}", what.to_lowercase())).on_hover_text(hover);
                    ui.end_row();
                };
                pick(ui, "Time", "When each reading was taken", &mut d.time);
                pick(ui, "Inside air", "The inside air's temperature, °C", &mut d.air);
                pick(ui, "Humidity", "The inside air's relative humidity, %", &mut d.humidity);
                ui.label("Outside air");
                let none = "none in this log".to_owned();
                let r = egui::ComboBox::from_id_salt("sensor log outside")
                    .selected_text(d.outside.and_then(|i| labels.get(i).cloned()).unwrap_or_else(|| none.clone()))
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut d.outside, None, none);
                        for (k, text) in labels.iter().enumerate() {
                            ui.selectable_value(&mut d.outside, Some(k), text);
                        }
                    })
                    .response;
                named(r, "Column of the outside air").on_hover_text("The outside air's temperature, °C, for fRsi");
                ui.end_row();
                let r = ui.label("Readings at most");
                let max = planck_engine::sensors::MAX_MINUTES;
                ui.add(egui::DragValue::new(&mut d.max_gap_min).range(0.0..=max).speed(1.0).max_decimals(1).suffix(" min apart"))
                    .labelled_by(r.id)
                    .on_hover_text("How far apart the readings around a capture time may be: the climate lies between them");
                ui.end_row();
                let r = ui.label("Logger clock");
                ui.add(egui::DragValue::new(&mut d.offset_min).range(-max..=max).speed(0.5).max_decimals(1).suffix(" min behind"))
                    .labelled_by(r.id)
                    .on_hover_text("Minutes the logger's clock ran behind the camera's (negative: ahead); added to the log's times");
                ui.end_row();
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                load = named(ui.button("Load"), "Load the sensor log").clicked();
                cancel = named(ui.button("Cancel"), "Don't load the sensor log").clicked();
            });
        });
        if !open || cancel {
            self.log_dialog = None;
            return;
        }
        if !load {
            return;
        }
        let Some(d) = self.log_dialog.take() else { return };
        let params = d.params();
        match (d.bytes, &d.path) {
            (Some(bytes), _) => {
                let p = params.as_object().cloned().unwrap_or_default();
                self.session.status =
                    match planck_engine::sensors::settings_from(&p).and_then(|s| self.session.load_sensor_log_bytes(&d.name, &bytes, s)) {
                        Ok(msg) => msg,
                        Err(e) => format!("error: {e}"),
                    };
                self.follow_session();
            }
            #[cfg(not(target_arch = "wasm32"))]
            (None, Some(path)) => {
                // Read again as the window read it: a file whose first line changed since (columns moved, while a
                // logger or a sync wrote it) is picked again, not read with numbers meant for other columns.
                let still = first_line_still(path, &d.first_raw);
                if let Err(e) = &still {
                    self.session.status = format!("error: {e}");
                } else if still == Ok(true) {
                    self.run_on_path("climate.loadLog", path, params);
                } else {
                    self.session.status = format!("error: {}: its first line changed since its columns were chosen; load it again", d.name);
                }
            }
            _ => {}
        }
    }
}

/// The file at `path` still has the first line `first` (its bytes), as the window read it; why not, where it can't
/// be read. Its bytes, not its text: lines added since may make the file read as Latin-1, not UTF-8.
#[cfg(not(target_arch = "wasm32"))]
fn first_line_still(path: &std::path::Path, first: &[u8]) -> Result<bool, String> {
    Ok(first_raw(&read_start(path)?) == first)
}

/// The first line of `bytes` that isn't blank, as the log's first line is taken, without its line end.
fn first_raw(bytes: &[u8]) -> &[u8] {
    // Blank as its text: a line that isn't UTF-8 makes the file Latin-1, one byte a character.
    let blank = |l: &[u8]| match std::str::from_utf8(l) {
        Ok(t) => t.trim().is_empty(),
        Err(_) => l.iter().all(|&b| char::from(b).is_whitespace()),
    };
    // Read as the log is: without the byte order mark.
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    bytes.split(|&b| b == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l)).find(|l| !blank(l)).unwrap_or_default()
}

/// The start of the file at `path`, enough for its first line.
#[cfg(not(target_arch = "wasm32"))]
fn read_start(path: &std::path::Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    // A pipe or a device would block or never end: only a regular file (the command checks again as it reads).
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return Err(format!("{}: not a regular file", path.display()));
    }
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(64 * 1024).read_to_end(&mut bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    // Cut at the last whole line, or without one where the text is still whole (a character cut in two would not be
    // UTF-8).
    if let Some(end) = bytes.iter().rposition(|&b| b == b'\n') {
        bytes.truncate(end + 1);
    } else if let Err(e) = std::str::from_utf8(&bytes)
        && e.error_len().is_none()
    {
        bytes.truncate(e.valid_up_to());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dialog(first: &[&str]) -> LogDialog {
        LogDialog::new("log.csv".to_owned(), None, None, first.iter().map(|s| (*s).to_owned()).collect(), Vec::new())
    }

    #[test]
    fn a_column_is_named_by_its_header_only_where_any_reading_of_the_file_gives_the_same_text() {
        // ASCII headers: by name.
        let d = dialog(&["Time", "Temp C", "RH", "Out"]);
        assert_eq!((d.column(0), d.column(1)), (json!("Time"), json!("Temp C")));
        // `°`: the whole file decides UTF-8 or Latin-1, and the window has only its start: by number.
        let d = dialog(&["Time", "Temp °C", "RH"]);
        assert_eq!((d.column(0), d.column(1)), (json!("Time"), json!(2)));
        // A reading for a first line, or a header named twice: by number.
        let d = dialog(&["2020-03-17T21:00:00", "20", "50"]);
        assert_eq!(d.column(0), json!(1));
        let d = dialog(&["Time", "T", "t"]);
        assert_eq!(d.column(1), json!(2));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_log_whose_columns_moved_since_they_were_chosen_is_not_loaded_by_their_numbers() {
        let path = std::env::temp_dir().join(format!("planck-sensor-log-moved-{}.csv", std::process::id()));
        std::fs::write(
            &path,
            "Time;Temp °C;RH
2020-03-17T21:00:00;20;50
",
        )
        .unwrap();
        let first = first_raw(&read_start(&path).unwrap()).to_vec();
        assert_eq!(first_line_still(&path, &first), Ok(true));
        // A line added that isn't UTF-8 (the file now reads as Latin-1): its first line is still the one chosen.
        let mut more = std::fs::read(&path).unwrap();
        more.extend_from_slice(b"2020-03-17T21:10:00;21;51;\xff\n");
        std::fs::write(&path, &more).unwrap();
        assert_eq!(first_line_still(&path, &first), Ok(true));
        std::fs::write(
            &path,
            "Time;RH;Temp °C
2020-03-17T21:00:00;50;20
",
        )
        .unwrap();
        assert_eq!(first_line_still(&path, &first), Ok(false));
        // Blank lines before the first: it is the one after them that is checked.
        std::fs::write(&path, "\r\n \nTime;Temp °C;RH\n2020-03-17T21:00:00;20;50\n").unwrap();
        let first = first_raw(&read_start(&path).unwrap()).to_vec();
        assert_eq!(first, "Time;Temp °C;RH".as_bytes());
        std::fs::write(&path, "\r\n \nTime;RH;Temp °C\n2020-03-17T21:00:00;50;20\n").unwrap();
        assert_eq!(first_line_still(&path, &first), Ok(false));
        // A byte order mark on a line of its own: blank too.
        std::fs::write(&path, "\u{feff}\r\nTime;Temp °C;RH\n2020-03-17T21:00:00;20;50\n").unwrap();
        let first = first_raw(&read_start(&path).unwrap()).to_vec();
        assert_eq!(first, "Time;Temp °C;RH".as_bytes());
        std::fs::write(&path, "\u{feff}\r\nTime;RH;Temp °C\n2020-03-17T21:00:00;50;20\n").unwrap();
        assert_eq!(first_line_still(&path, &first), Ok(false));
        // Gone meanwhile: said as such, not as a first line changed.
        std::fs::remove_file(&path).unwrap();
        assert!(first_line_still(&path, &first).is_err());
    }
}
