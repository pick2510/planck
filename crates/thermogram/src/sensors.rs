//! A log of the climate kept by sensors (a data logger's CSV export): the inside air's temperature and relative
//! humidity, and the outside air's temperature, at the times they were read. A thermogram takes the climate at its
//! capture time from it (`docs/building.md`).
//!
//! - **Layout:** one reading per line, its fields separated by `;`, a tab or `,` (the first line decides), quoted or
//!   not; a decimal comma is allowed where `,` doesn't separate the fields. The columns are named by the caller, by
//!   their header's text or their number (from 1). Lines before the first one whose time reads are a header and
//!   skipped; after it, a time or a value that doesn't read is an error naming its line. A line with the time, the
//!   inside temperature or the humidity empty is a gap in the log and passed over; an empty outside temperature is a
//!   reading without one.
//! - **Times:** ISO 8601 (`2026-01-05T14:30:00`, a space for the `T`, seconds and fractions optional, with or
//!   without an offset such as `+01:00` or `Z`), `05.01.2026 14:30[:00]`, `2026/01/05 14:30[:00]`, or a number of
//!   seconds since 1970-01-01 UTC. A log has offsets throughout (instants, compared with the capture's instant) or
//!   none (the wall clock, compared with the capture's local time).
//! - **Between readings:** each value is linear between the two readings around the time, as long as they are at
//!   most a given time apart; a reading at the time itself is taken as it is.

use chrono::{DateTime, Duration, FixedOffset, NaiveDateTime};

use crate::compare::{Sep, unquote};

/// A log larger than this is refused unread.
pub const MAX_LEN: usize = 64 << 20;
/// The most readings a log holds.
pub const MAX_READINGS: usize = 1_000_000;
/// The highest column number a log's column may have.
pub const MAX_COLUMN: usize = 1_000;

/// Where a value is in the log's lines: the column whose header has this text (case and surrounding spaces
/// ignored), or the column with this number, from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Column {
    Named(String),
    Number(usize),
}

/// The log's columns: the time, the inside air's temperature (°C) and relative humidity (%), and the outside air's
/// temperature (°C), if the log has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Columns {
    pub time: Column,
    pub air: Column,
    pub humidity: Column,
    pub outside: Option<Column>,
}

/// A reading: when (UTC for a log with offsets, else the wall clock), and the values.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Reading {
    at: NaiveDateTime,
    air_c: f64,
    humidity_pct: f64,
    outside_c: Option<f64>,
}

/// A log read: its readings in time order.
#[derive(Debug, Clone, PartialEq)]
pub struct Log {
    readings: Vec<Reading>,
    /// Its times carry offsets (they are instants, kept in UTC).
    zoned: bool,
    /// Lines passed over as gaps (a required value empty).
    pub gaps: usize,
}

/// The climate at a time, and the readings it came from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub air_c: f64,
    pub humidity_pct: f64,
    /// `None` where the log has no outside temperature there (either reading without one).
    pub outside_c: Option<f64>,
    /// The readings it lies between (the same twice for a reading at the time), as the log gives them: UTC when
    /// [`Log::zoned`], else the wall clock.
    pub from: NaiveDateTime,
    pub to: NaiveDateTime,
}

/// The texts of the first line's fields, to name the columns by (a header, or the first reading).
pub fn first_line(data: &[u8]) -> Result<Vec<String>, String> {
    let text = text(data)?;
    let line = text.lines().map(|l| l.trim_end_matches('\r')).find(|l| !l.trim().is_empty()).ok_or("the log is empty")?;
    let sep = separator(line)?;
    Ok(sep.fields(line).take(MAX_COLUMN).map(|f| unquote(f).to_owned()).collect())
}

/// The log's first line that isn't blank (its header, or its first reading), as text: read as UTF-8 where that line
/// is UTF-8, else as Latin-1, so lines added after it don't change it as they may change how the whole file reads.
/// Without the byte order mark and the line end; `None` without such a line.
pub fn header_line(data: &[u8]) -> Option<String> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    data.split(|&b| b == b'\n')
        .map(|l| l.strip_suffix(b"\r").unwrap_or(l))
        .map(|l| std::str::from_utf8(l).map_or_else(|_| l.iter().map(|&b| char::from(b)).collect(), str::to_owned))
        .find(|l| !l.trim().is_empty())
}

/// Reads a log.
pub fn read(data: &[u8], columns: &Columns) -> Result<Log, String> {
    let text = text(data)?;
    let mut lines = text.lines().enumerate().map(|(i, l)| (i + 1, l.trim_end_matches('\r'))).filter(|(_, l)| !l.trim().is_empty());
    let (first_number, first) = lines.next().ok_or("the log is empty")?;
    let sep = separator(first)?;
    let header: Vec<&str> = sep.fields(first).take(MAX_COLUMN.saturating_add(1)).map(unquote).collect();
    let index = |c: &Column, what: &str| -> Result<usize, String> {
        match c {
            Column::Number(n) if (1..=MAX_COLUMN).contains(n) => Ok(n - 1),
            Column::Number(n) => Err(format!("the {what} column's number must be from 1 to {MAX_COLUMN}, not {n}")),
            // Within the first MAX_COLUMN fields, as the readings keep them.
            Column::Named(name) => header
                .iter()
                .take(MAX_COLUMN)
                .position(|h| h.trim().eq_ignore_ascii_case(name.trim()))
                .ok_or_else(|| format!("the log's first line has no column \"{name}\" for the {what}")),
        }
    };
    let time = index(&columns.time, "time")?;
    let air = index(&columns.air, "inside temperature")?;
    let humidity = index(&columns.humidity, "inside humidity")?;
    let outside = columns.outside.as_ref().map(|c| index(c, "outside temperature")).transpose()?;
    let decimal_comma = sep != Sep::Comma;

    let mut readings = Vec::new();
    let mut zoned = None;
    let mut gaps = 0usize;
    for (number, line) in std::iter::once((first_number, first)).chain(lines) {
        let raw: Vec<&str> = sep.fields(line).take(MAX_COLUMN).collect();
        let field = |i: usize| raw.get(i).map_or("", |f| unquote(f));
        // A decimal comma also in quotes, where `,` separates the fields (as spreadsheets write `"21,5"`).
        let quoted = |i: usize| raw.get(i).is_some_and(|f| f.trim().starts_with('"'));
        let t = field(time);
        let Some((at, has_zone)) = parse_time(t) else {
            if zoned.is_none() {
                continue; // a header line
            }
            if t.is_empty() {
                gaps = gaps.saturating_add(1);
                continue;
            }
            return Err(format!("line {number}: the time \"{t}\" doesn't read (ISO 8601, 05.01.2026 14:30, or seconds since 1970)"));
        };
        match zoned {
            None => zoned = Some(has_zone),
            Some(z) if z != has_zone => {
                return Err(format!("line {number}: the log's times must all carry an offset (such as +01:00) or none"));
            }
            Some(_) => {}
        }
        let value = |i: usize, what: &str| -> Result<Option<f64>, String> {
            let f = field(i);
            if f.is_empty() {
                return Ok(None);
            }
            let v = if decimal_comma || quoted(i) { f.replace(',', ".").parse::<f64>() } else { f.parse::<f64>() };
            match v {
                Ok(v) if v.is_finite() => Ok(Some(v)),
                _ => Err(format!("line {number}: the {what} \"{f}\" is not a number")),
            }
        };
        let (Some(air_c), Some(humidity_pct)) = (value(air, "inside temperature")?, value(humidity, "inside humidity")?) else {
            gaps = gaps.saturating_add(1);
            continue;
        };
        let outside_c = outside.map(|i| value(i, "outside temperature")).transpose()?.flatten();
        if readings.len() >= MAX_READINGS {
            return Err(format!("the log has more than {MAX_READINGS} readings"));
        }
        readings.push(Reading { at, air_c, humidity_pct, outside_c });
    }
    if readings.is_empty() {
        return Err("the log has no reading with a time, an inside temperature and an inside humidity".to_owned());
    }
    // Loggers write in time order; a log joined from parts may not be. Stable: readings at the same time keep theirs.
    readings.sort_by_key(|r| r.at);
    Ok(Log { readings, zoned: zoned.unwrap_or(false), gaps })
}

impl Log {
    /// How many readings it holds.
    pub fn len(&self) -> usize {
        self.readings.len()
    }

    /// Never: a log read has a reading.
    pub fn is_empty(&self) -> bool {
        self.readings.is_empty()
    }

    /// Whether its times carry offsets: then they are given here in UTC, else as the wall clock.
    pub fn zoned(&self) -> bool {
        self.zoned
    }

    /// The first and the last reading's time.
    pub fn span(&self) -> Option<(NaiveDateTime, NaiveDateTime)> {
        Some((self.readings.first()?.at, self.readings.last()?.at))
    }

    /// Whether any reading has the outside temperature.
    pub fn has_outside(&self) -> bool {
        self.readings.iter().any(|r| r.outside_c.is_some())
    }

    /// The climate at `captured`. `offset` is added to the log's times (a logger's clock that ran behind the
    /// camera's takes a positive one); `max_gap` is how far apart the readings around the time may be.
    pub fn at(&self, captured: DateTime<FixedOffset>, offset: Duration, max_gap: Duration) -> Result<Sample, String> {
        let wanted = if self.zoned { captured.naive_utc() } else { captured.naive_local() };
        let t = wanted.checked_sub_signed(offset).ok_or("the clock offset is out of range")?;
        let shown = |at: NaiveDateTime| {
            let at = at.checked_add_signed(offset).unwrap_or(at);
            if self.zoned { format!("{} UTC", at.format("%Y-%m-%d %H:%M:%S")) } else { at.format("%Y-%m-%d %H:%M:%S").to_string() }
        };
        let i = self.readings.partition_point(|r| r.at < t);
        if let Some(r) = self.readings.get(i).filter(|r| r.at == t) {
            return Ok(Sample { air_c: r.air_c, humidity_pct: r.humidity_pct, outside_c: r.outside_c, from: r.at, to: r.at });
        }
        let (Some(a), Some(b)) = (i.checked_sub(1).and_then(|j| self.readings.get(j)), self.readings.get(i)) else {
            let (first, last) = self.span().ok_or("the log is empty")?;
            return Err(format!("the log runs from {} to {}, not over {}", shown(first), shown(last), shown(t)));
        };
        let gap = b.at.signed_duration_since(a.at);
        if gap > max_gap {
            return Err(format!(
                "the log's readings around {} are {} min apart ({} and {}), more than the {} min allowed",
                shown(t),
                gap.num_minutes(),
                shown(a.at),
                shown(b.at),
                max_gap.num_minutes()
            ));
        }
        // In nanoseconds: readings less than a millisecond apart are weighed too.
        let ns = |d: chrono::TimeDelta| d.num_nanoseconds().map_or_else(|| d.num_milliseconds() as f64 * 1e6, |n| n as f64);
        #[allow(clippy::cast_precision_loss)] // a gap is at most MAX_MINUTES: far below 2^52 ns
        let w = ns(t.signed_duration_since(a.at)) / ns(gap).max(1.0);
        let lerp = |x: f64, y: f64| x + (y - x) * w;
        Ok(Sample {
            air_c: lerp(a.air_c, b.air_c),
            humidity_pct: lerp(a.humidity_pct, b.humidity_pct),
            outside_c: a.outside_c.zip(b.outside_c).map(|(x, y)| lerp(x, y)),
            from: a.at,
            to: b.at,
        })
    }
}

/// The log's text: UTF-8 (a byte order mark left out), else Latin-1, as older Windows programs write it (`°C`).
fn text(data: &[u8]) -> Result<std::borrow::Cow<'_, str>, String> {
    if data.len() > MAX_LEN {
        return Err(format!("the log is larger than {} MiB", MAX_LEN >> 20));
    }
    // The byte order mark goes in either case (a UTF-8 file with a stray Latin-1 byte keeps its first header).
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    Ok(match std::str::from_utf8(data) {
        Ok(text) => std::borrow::Cow::Borrowed(text),
        Err(_) => std::borrow::Cow::Owned(data.iter().map(|&b| char::from(b)).collect()),
    })
}

fn separator(line: &str) -> Result<Sep, String> {
    match Sep::of(line) {
        Sep::Space => Err("the log's fields must be separated by ;, a tab or , (a time holds spaces)".to_owned()),
        s => Ok(s),
    }
}

/// A time as a log gives it, and whether it carries an offset; UTC for one that does.
fn parse_time(s: &str) -> Option<(NaiveDateTime, bool)> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some((d.naive_utc(), true));
    }
    for f in ["%Y-%m-%d %H:%M:%S%.f%:z", "%Y-%m-%d %H:%M:%S%.f%z", "%Y-%m-%dT%H:%M:%S%.f%z", "%Y-%m-%dT%H:%M%:z", "%Y-%m-%d %H:%M%:z"] {
        if let Ok(d) = DateTime::parse_from_str(s, f) {
            return Some((d.naive_utc(), true));
        }
    }
    if let Some(rest) = s.strip_suffix('Z') {
        return parse_local(rest).map(|t| (t, true));
    }
    if let Some(t) = parse_local(s) {
        return Some((t, false));
    }
    // Seconds since 1970 (UTC), as some loggers write; whole or with a fraction.
    let secs: f64 = s.parse().ok().filter(|v: &f64| v.is_finite() && *v >= 0.0 && *v < 1e11)?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked: from 0 to 1e11
    let (whole, nanos) = (secs.trunc() as i64, ((secs.fract() * 1e9).round() as u32).min(999_999_999));
    DateTime::from_timestamp(whole, nanos).map(|d| (d.naive_utc(), true))
}

fn parse_local(s: &str) -> Option<NaiveDateTime> {
    const FORMATS: [&str; 8] = [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M",
        "%d.%m.%Y %H:%M:%S%.f",
        "%d.%m.%Y %H:%M",
        "%Y/%m/%d %H:%M:%S%.f",
        "%Y/%m/%d %H:%M",
    ];
    FORMATS.iter().find_map(|f| NaiveDateTime::parse_from_str(s, f).ok())
}
