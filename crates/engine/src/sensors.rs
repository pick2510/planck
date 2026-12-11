//! The sensor log of the session: a data logger's CSV of the inside and outside air (`planck_thermogram::sensors`).
//! While one is loaded, each file opened without a climate of its own takes the log's at its capture time
//! (`docs/building.md`); `climate.fromLog` takes it again for the open file, replacing what it has. The climate
//! taken is the file's like one given by hand, and is saved with its analysis, naming the log it came from.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::Duration;
use planck_thermogram::building;
use planck_thermogram::humidity::Climate;
use planck_thermogram::sensors::{self, Column, Columns, Log};
use serde_json::{Map, Value, json};

use crate::Session;

/// How far apart the readings around a capture time may be when none is given, minutes.
pub const DEFAULT_MAX_GAP_MIN: f64 = 30.0;
/// The largest gap and the largest clock offset that may be given, minutes (a week).
pub const MAX_MINUTES: f64 = 7.0 * 24.0 * 60.0;

/// How a log is read and matched: its columns, how far apart the readings around a capture time may be, and the
/// minutes added to its times to bring its clock to the camera's.
#[derive(Debug, Clone, PartialEq)]
pub struct LogSettings {
    pub columns: Columns,
    pub max_gap_min: f64,
    pub offset_min: f64,
}

/// A loaded log: its name (and file, when read from one), how it is read and matched, and its readings.
#[derive(Debug, Clone)]
pub(crate) struct SensorLog {
    pub name: String,
    pub path: Option<PathBuf>,
    /// `path` as a project names it, worked out once as it is loaded: the log a project names is known by it, even
    /// after the links on its way change.
    pub key: Option<PathBuf>,
    pub settings: LogSettings,
    pub log: Arc<Log>,
}

/// What the viewer and `inspect` show of the loaded log.
#[derive(Debug, Clone, PartialEq)]
pub struct LogInfo {
    pub name: String,
    pub path: Option<PathBuf>,
    pub settings: LogSettings,
    pub readings: usize,
    pub gaps: usize,
    /// The first and the last reading's time, as the log gives it ("UTC" added where its times carry offsets).
    pub first: String,
    pub last: String,
    pub has_outside: bool,
}

impl LogInfo {
    /// As `inspect` gives it.
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "path": self.path.as_ref().map(|p| p.display().to_string()),
            "columns": columns_json(&self.settings.columns),
            "maxGap": self.settings.max_gap_min,
            "offset": self.settings.offset_min,
            "readings": self.readings,
            "gaps": self.gaps,
            "first": self.first,
            "last": self.last,
            "outside": self.has_outside,
        })
    }
}

/// The columns as a command takes them back: a name as text, a number as a number.
pub fn columns_json(c: &Columns) -> Value {
    let one = |c: &Column| match c {
        Column::Named(n) => json!(n),
        Column::Number(n) => json!(n),
    };
    json!({ "time": one(&c.time), "air": one(&c.air), "humidity": one(&c.humidity), "outside": c.outside.as_ref().map(one) })
}

/// The settings as `climate.loadLog` takes them: `time`, `air`, `humidity` (each a header's text or a column's
/// number from 1), `outside` (optional), `maxGap` and `offset` (minutes, optional).
pub fn settings_from(p: &Map<String, Value>) -> Result<LogSettings, String> {
    let column = |key: &str| -> Result<Option<Column>, String> {
        match p.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(Column::Named(s.trim().to_owned()))),
            Some(v) => match v.as_u64() {
                Some(n) if n >= 1 && n <= sensors::MAX_COLUMN as u64 => Ok(Some(Column::Number(usize::try_from(n).unwrap_or(1)))),
                _ => Err(format!("{key}: a column's header text, or its number from 1 to {}", sensors::MAX_COLUMN)),
            },
        }
    };
    let required = |key: &str| column(key)?.ok_or_else(|| format!("{key} (the log's column) is required"));
    let minutes = |key: &str, default: f64, low: f64| -> Result<f64, String> {
        match p.get(key) {
            None | Some(Value::Null) => Ok(default),
            Some(v) => v
                .as_f64()
                .filter(|m| m.is_finite() && *m >= low && *m <= MAX_MINUTES)
                .ok_or_else(|| format!("{key}: minutes, from {low} to {MAX_MINUTES}")),
        }
    };
    Ok(LogSettings {
        columns: Columns { time: required("time")?, air: required("air")?, humidity: required("humidity")?, outside: column("outside")? },
        max_gap_min: minutes("maxGap", DEFAULT_MAX_GAP_MIN, 0.0)?,
        offset_min: minutes("offset", 0.0, -MAX_MINUTES)?,
    })
}

fn duration(minutes: f64) -> Duration {
    #[allow(clippy::cast_possible_truncation)] // at most a week in milliseconds
    Duration::milliseconds((minutes * 60_000.0).round() as i64)
}

/// A value to 0.01: a logger's readings carry no more, and a value worked out between two of them reads plainly.
fn hundredths(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

impl Session {
    /// Loads a sensor log from a file (`climate.loadLog`): see [`Session::load_sensor_log_bytes`].
    pub fn load_sensor_log(&mut self, path: &Path, settings: LogSettings) -> Result<String, String> {
        self.load_sensor_log_file(path, settings, true, None)
    }

    /// [`Session::load_sensor_log`], refused when the log's first line (as [`sensors::header_line`] reads it) isn't
    /// `header`: its columns, chosen by number from that line, may have moved since.
    pub fn load_sensor_log_with_header(&mut self, path: &Path, settings: LogSettings, header: &str) -> Result<String, String> {
        self.load_sensor_log_file(path, settings, true, Some(header))
    }

    /// Loads a sensor log from a file; the open file takes its climate from it only if `apply` (a project's log
    /// is loaded before its first file opens, not for the file it replaces).
    pub(crate) fn load_sensor_log_file(&mut self, path: &Path, settings: LogSettings, apply: bool, header: Option<&str>) -> Result<String, String> {
        // The file as a project names it, worked out first and read there: the readings and the name a project keeps
        // are of the same file, even with a link on the way changed meanwhile.
        let key = crate::project::key(path);
        // A log's own limit, checked before reading, not the larger one of a thermogram.
        let data = crate::read_regular_capped_at(&key, sensors::MAX_LEN as u64)?;
        let name = crate::file_name(path);
        if let Some(h) = header
            && sensors::header_line(&data).as_deref() != Some(h)
        {
            return Err(format!("{name}: its first line isn't the one its columns were chosen from (they may have moved); choose them again"));
        }
        let msg = self.load_log(&name, &data, settings, apply)?;
        if let Some(l) = self.sensor_log.as_mut() {
            l.path = Some(path.to_path_buf());
            l.key = Some(key);
        }
        Ok(msg + &self.remember_log_in_project())
    }

    /// Loads a sensor log from its bytes, as [`Session::load_sensor_log`] does from a file (the browser's page hands
    /// a picked file over so), in place of one loaded before. The open file takes its climate from it if it has
    /// none.
    pub fn load_sensor_log_bytes(&mut self, name: &str, data: &[u8], settings: LogSettings) -> Result<String, String> {
        self.load_log(name, data, settings, true)
    }

    fn load_log(&mut self, name: &str, data: &[u8], settings: LogSettings, apply: bool) -> Result<String, String> {
        let log = sensors::read(data, &settings.columns).map_err(|e| format!("{name}: {e}"))?;
        self.sensor_log = Some(SensorLog { name: name.to_owned(), path: None, key: None, settings, log: Arc::new(log) });
        let info = self.sensor_log_info().ok_or("no sensor log is loaded")?;
        let gaps = match info.gaps {
            0 => String::new(),
            1 => ", 1 line without a value passed over".to_owned(),
            n => format!(", {n} lines without a value passed over"),
        };
        let mut msg = format!("Sensor log {name}: {} readings from {} to {}{gaps}", info.readings, info.first, info.last);
        // Small numbers read as seconds since 1970: a column of line numbers taken for the time.
        if info.first.starts_with("1970-") {
            msg += " (its times start in 1970: is the time column right?)";
        }
        if apply && self.doc.as_ref().is_some_and(|d| d.climate.is_none()) {
            msg += &self.climate_from_log_on_open();
        }
        Ok(msg)
    }

    /// Unloads the sensor log; the climates files took from it stay theirs.
    /// With none loaded, a project naming one that didn't load stops naming it.
    pub fn remove_sensor_log(&mut self) -> Result<String, String> {
        if let Some(log) = self.sensor_log.take() {
            return Ok(format!("Removed the sensor log {}{}", log.name, self.remember_log_in_project()));
        }
        let named = self.project_log_name().ok_or("no sensor log is loaded")?;
        let note = self.remember_log_in_project();
        Ok(format!("The project no longer names the sensor log {named}{note}"))
    }

    /// The loaded sensor log, as the viewer and `inspect` show it.
    pub fn sensor_log_info(&self) -> Option<LogInfo> {
        let l = self.sensor_log.as_ref()?;
        let (first, last) = l.log.span()?;
        let shown = |t: chrono::NaiveDateTime| {
            let t = t.format("%Y-%m-%d %H:%M:%S").to_string();
            if l.log.zoned() { format!("{t} UTC") } else { t }
        };
        Some(LogInfo {
            name: l.name.clone(),
            path: l.path.clone(),
            settings: l.settings.clone(),
            readings: l.log.len(),
            gaps: l.log.gaps,
            first: shown(first),
            last: shown(last),
            has_outside: l.log.has_outside(),
        })
    }

    /// Takes the open file's climate from the sensor log at its capture time (`climate.fromLog`), replacing the one
    /// it has; its risk settings stay. Without the outside air there, or with outside air the formula can't use
    /// against this inside air, the climate comes without it, and the message says so.
    pub fn climate_from_log(&mut self) -> Result<String, String> {
        let l = self.sensor_log.as_ref().ok_or("no sensor log is loaded (climate.loadLog)")?;
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let captured = doc.t.metadata.captured.ok_or("the file has no capture time to find in the log")?;
        let s = l.log.at(captured, duration(l.settings.offset_min), duration(l.settings.max_gap_min))?;
        // Hundredths, as a hand gives them; a humidity below that kept as it is (rounded, it would be none).
        let humidity = if s.humidity_pct < 0.01 { s.humidity_pct } else { hundredths(s.humidity_pct) };
        let c = Climate::new(hundredths(s.air_c), humidity)?;
        let (outside, note) = match s.outside_c.map(hundredths) {
            None if l.settings.columns.outside.is_some() => (None, "; no outside air there in the log".to_owned()),
            None => (None, String::new()),
            Some(e) => match building::check_outside(&c, e) {
                Ok(e) => (Some(e), String::new()),
                Err(why) => (None, format!("; outside air left out: {why}")),
            },
        };
        let from = format!("the sensor log {}", saved_name(&l.name));
        // The readings' times as the camera's clock has them (the offset added), as the log's span is said.
        let offset = duration(l.settings.offset_min);
        let shown = |t: chrono::NaiveDateTime| {
            let t = t.checked_add_signed(offset).unwrap_or(t).format("%H:%M:%S").to_string();
            if l.log.zoned() { format!("{t} UTC") } else { t }
        };
        let when = if s.from == s.to {
            format!("the reading at {}", shown(s.from))
        } else {
            format!("between the readings at {} and {}", shown(s.from), shown(s.to))
        };
        let had_outside = self.doc.as_ref().is_some_and(|d| d.outside_c.is_some());
        let doc = self.doc_mut()?;
        (doc.climate, doc.outside_c, doc.climate_from) = (Some(c), outside, Some(from.clone()));
        self.invalidate();
        // On opening a file, before it's marked saved: a range following the climate is part of what's saved.
        self.follow_climate();
        let mut msg = format!("Inside air {} °C and {} % from {from} ({when})", c.air_c, c.humidity_pct);
        if let Some(e) = outside {
            msg += &format!(", outside air {e} °C");
        }
        if outside.is_none() && had_outside {
            msg += "; the outside air given before is removed";
        }
        Ok(msg + &note)
    }

    /// On opening a file (or going back to its own analysis): with a sensor log loaded and no climate of its own,
    /// it takes the log's. "; climate from …" or "; no climate from the sensor log: why"; empty without a log or
    /// with a climate.
    pub(crate) fn climate_from_log_on_open(&mut self) -> String {
        if self.sensor_log.is_none() || self.doc.as_ref().is_none_or(|d| d.climate.is_some()) {
            return String::new();
        }
        match self.climate_from_log() {
            Ok(m) => format!("; {}", lower_first(&m)),
            Err(e) => format!("; no climate from the sensor log: {e}"),
        }
    }

    /// The sensor log's file as a project names it, and its settings, for a project to remember (`None` for one not
    /// read from a file).
    pub(crate) fn sensor_log_source(&self) -> Option<(PathBuf, LogSettings)> {
        let l = self.sensor_log.as_ref()?;
        Some((l.key.clone()?, l.settings.clone()))
    }
}

/// A log's name as a saved climate names it: on one line, at most [`crate::climate::MAX_FROM`] characters with
/// "the sensor log " before it.
fn saved_name(name: &str) -> String {
    let one_line: String = name.chars().map(|c| if crate::climate::breaks_line(c) { ' ' } else { c }).collect();
    let name = one_line.trim();
    let name = if name.is_empty() { "without a name" } else { name };
    name.chars().take(crate::climate::MAX_FROM - "the sensor log ".len()).collect()
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_lowercase().chain(c).collect())
}
