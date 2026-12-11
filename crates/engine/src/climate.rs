//! The inside air, given by hand for the open file, and with it the outside air's temperature and when a surface is
//! at risk: the dew point, the relative humidity the air has at each pixel's surface, the temperature factor fRsi,
//! and the surfaces at risk of mould or condensation (`docs/building.md`). Saved in the analysis as `climate` and
//! `risk`.

use std::sync::Arc;

use planck_thermogram::building::{self, Building, Limits};
use planck_thermogram::humidity::Climate;
use planck_thermogram::plain;
use serde_json::{Map, Value, json};

use crate::{ReadingsKey, Session};

/// Each measurement's share at risk, with the readings and critical temperature it was worked out for.
pub(crate) type RiskCache = (ReadingsKey, u32, Arc<[Option<f64>]>);

/// A risk setting as a command gives it: whichever is given (the rest kept). `frsi`: `Some(None)` for none.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RiskChange {
    pub humidity: Option<f64>,
    pub frsi: Option<Option<f64>>,
    pub show: Option<bool>,
}

impl Session {
    /// Sets the inside air's temperature (°C) and relative humidity (%). `outside`: the outside air's temperature
    /// (°C) for fRsi, `Some(None)` to remove it, `None` to keep it (checked again against the new inside air).
    pub fn set_climate(&mut self, air_c: f64, humidity_pct: f64, outside: Option<Option<f64>>) -> Result<String, String> {
        let c = Climate::new(air_c, humidity_pct)?;
        let doc = self.doc_mut()?;
        let outside = match outside {
            Some(Some(e)) => Some(building::check_outside(&c, e)?),
            Some(None) => None,
            None => doc
                .outside_c
                .map(|e| building::check_outside(&c, e).map_err(|e| format!("{e} (give another outside temperature, or null)")))
                .transpose()?,
        };
        (doc.climate, doc.outside_c, doc.climate_from) = (Some(c), outside, None);
        self.invalidate();
        // Called directly (not as a command): a range following the climate follows it here too.
        self.follow_climate();
        let mut msg = format!("Inside air {air_c} °C and {humidity_pct} %: {}", dew_point_text(&c));
        if let Some(e) = outside {
            msg += &format!(", outside air {e} °C");
        }
        Ok(msg)
    }

    /// The range from the climate: the outside air (fRsi 0) to the inside air (fRsi 1), °C; `None` without both.
    pub fn climate_span(&self) -> Option<(f32, f32)> {
        let b = self.building()?;
        #[allow(clippy::cast_possible_truncation)] // air temperatures are bounded far inside f32
        Some((b.outside_c? as f32, b.climate.air_c as f32))
    }

    /// The range follows the climate: from the outside air to the inside air, as the climate changes and as other
    /// files bring theirs. Needs both (`climate.set` with `outside`).
    pub fn fit_range_to_climate(&mut self) -> Result<String, String> {
        let (lo, hi) = self.climate_span().ok_or("give the inside climate and the outside air first (climate.set)")?;
        self.view.auto_range = false;
        self.view.climate_range = true;
        self.follow_climate();
        let u = self.view.unit;
        Ok(format!("Range from the outside air to the inside air: {} to {} (fRsi 0 to 1)", u.format(Some(lo)), u.format(Some(hi))))
    }

    /// A range following the climate takes its span, where there is one; without, it stays as it was until one is
    /// given.
    pub(crate) fn follow_climate(&mut self) {
        if self.view.climate_range
            && let Some(span) = self.climate_span()
            && span != self.view.range
        {
            self.view.range = span;
            self.invalidate();
        }
    }

    /// Removes the inside climate, and with it the outside temperature and the risk settings.
    pub fn clear_climate(&mut self) -> Result<String, String> {
        let doc = self.doc_mut()?;
        if doc.climate.take().is_none() {
            return Err("no inside climate is given".to_owned());
        }
        (doc.outside_c, doc.limits, doc.show_risk, doc.climate_from) = (None, Limits::default(), false, None);
        self.invalidate();
        Ok("Removed the inside climate".to_owned())
    }

    /// Changes when a surface is at risk, and whether those at risk are shown: what is given.
    pub fn set_risk(&mut self, c: RiskChange) -> Result<String, String> {
        let doc = self.doc_mut()?;
        if doc.climate.is_none() {
            return Err("no inside climate is given (climate.set)".to_owned());
        }
        let limits = Limits::new(c.humidity.unwrap_or(doc.limits.humidity_pct), c.frsi.unwrap_or(doc.limits.frsi))?;
        doc.limits = limits;
        if let Some(show) = c.show {
            doc.show_risk = show;
        }
        self.invalidate();
        let b = self.building().ok_or("no inside climate is given")?;
        let mut msg = match b.critical_c() {
            Some(t) => format!("At risk at or below {t:.1} °C ({})", criteria_text(&b)),
            None => "No surface temperature is at risk with these limits (outside the formula's range)".to_owned(),
        };
        if b.limits.frsi.is_some() && b.outside_c.is_none() {
            msg += "; the fRsi limit acts only with the outside air temperature (climate.set's outside)";
        }
        Ok(msg)
    }

    /// The inside climate given for the open file.
    pub fn climate(&self) -> Option<Climate> {
        self.doc.as_ref().and_then(|d| d.climate)
    }

    /// Where the open file's climate came from when it wasn't given by hand ("the sensor log NAME").
    pub fn climate_from(&self) -> Option<&str> {
        self.doc.as_ref().filter(|d| d.climate.is_some()).and_then(|d| d.climate_from.as_deref())
    }

    /// The inside climate with the outside temperature and the limits; `None` without a climate.
    pub fn building(&self) -> Option<Building> {
        let d = self.doc.as_ref()?;
        Some(Building { climate: d.climate?, outside_c: d.outside_c, limits: d.limits })
    }

    /// Whether the surfaces at risk are shown.
    pub fn risk_shown(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.show_risk && d.climate.is_some())
    }

    /// The critical temperature the picture marks the surfaces at risk below, when they are shown.
    pub fn shown_risk(&self) -> Option<f32> {
        #[allow(clippy::cast_possible_truncation)] // a temperature in the formula's range
        self.risk_shown().then(|| self.building()?.critical_c().map(|t| t as f32)).flatten()
    }

    /// Each measurement's share at risk, per cent, from the temperatures it is read with (`None` without a climate,
    /// a critical temperature, or a temperature read); worked out again only when they or the critical temperature
    /// change.
    pub fn risk_shares(&self) -> Arc<[Option<f64>]> {
        let Some(doc) = self.doc.as_ref() else { return Arc::from([]) };
        #[allow(clippy::cast_possible_truncation)] // a temperature in the formula's range
        let Some(critical) = self.building().and_then(|b| b.critical_c()).map(|t| t as f32) else {
            return doc.measurements.iter().map(|_| None).collect();
        };
        let key = self.readings_key(doc);
        if let Some((k, c, shares)) = self.risk.borrow().as_ref()
            && *k == key
            && *c == critical.to_bits()
        {
            return Arc::clone(shares);
        }
        // Those with the same local parameters read from one image, worked out once while it is at hand (as the
        // readings are): taken one by one, many sets would push each other's out of the images kept.
        let ms = &doc.measurements;
        let keys: Vec<Option<String>> = ms.iter().map(|m| m.parameters.filter(|p| !p.is_empty()).map(|p| format!("{p:?}"))).collect();
        let mut out: Vec<Option<Option<f64>>> = vec![None; ms.len()];
        for (i, m) in ms.iter().enumerate() {
            if out.get(i).is_some_and(Option::is_some) {
                continue;
            }
            let image = self.read_by(m);
            for (j, n) in ms.iter().enumerate().skip(i) {
                if let Some(slot) = out.get_mut(j).filter(|s| s.is_none())
                    && keys.get(j) == keys.get(i)
                {
                    *slot = Some(image.as_ref().and_then(|t| n.share_at_or_below(t, critical)));
                }
            }
        }
        let shares: Arc<[Option<f64>]> = out.into_iter().map(Option::flatten).collect();
        *self.risk.borrow_mut() = Some((key, critical.to_bits(), Arc::clone(&shares)));
        shares
    }

    /// Each pixel's surface humidity (%), from the temperatures shown (`NaN` where there is none), as an image.
    pub fn surface_humidity_map(&self) -> Result<planck_thermogram::Thermogram, String> {
        let c = self.climate().ok_or("no inside climate is given (climate.set)")?;
        self.map_by(|t| c.surface_humidity_pct(t))
    }

    /// Each pixel's temperature factor, from the temperatures shown (`NaN` where there is none), as an image.
    pub fn frsi_map(&self) -> Result<planck_thermogram::Thermogram, String> {
        let b = self.building().ok_or("no inside climate is given (climate.set)")?;
        b.outside_c.ok_or("no outside air temperature is given (climate.set with outside)")?;
        self.map_by(|t| b.frsi(t))
    }

    fn map_by(&self, f: impl Fn(f64) -> Option<f64>) -> Result<planck_thermogram::Thermogram, String> {
        let picture = self.picture().ok_or("no file is open")?;
        #[allow(clippy::cast_possible_truncation)] // a per cent or a ratio
        let values = picture.celsius().iter().map(|&t| f(f64::from(t)).map_or(f32::NAN, |v| v as f32)).collect();
        planck_thermogram::Thermogram::new(picture.width(), picture.height(), values, planck_thermogram::SourceFormat::Tiff)
            .map_err(|e| e.to_string())
    }

    /// Saves the surface humidity map: a 32-bit float TIFF marked as planck's surface humidity map (never read as
    /// temperatures), or CSV text, in per cent.
    pub fn export_surface_humidity(&mut self, path: &std::path::Path, separator: Option<plain::CsvSeparator>) -> Result<String, String> {
        self.export_map(path, separator, plain::Map::SurfaceHumidity)
    }

    /// Saves the fRsi map as [`Session::export_surface_humidity`] does the surface humidity's.
    pub fn export_frsi(&mut self, path: &std::path::Path, separator: Option<plain::CsvSeparator>) -> Result<String, String> {
        self.export_map(path, separator, plain::Map::Frsi)
    }

    fn export_map(&mut self, path: &std::path::Path, separator: Option<plain::CsvSeparator>, map: plain::Map) -> Result<String, String> {
        self.refuse_input(path)?;
        let what = if map == plain::Map::Frsi { "the fRsi map" } else { "the surface humidity map" };
        let csv = match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("tif" | "tiff") if separator.is_none() => None,
            Some("csv") => Some(separator.unwrap_or_default()),
            Some("tif" | "tiff") => return Err("separator: only for CSV (a .csv path)".to_owned()),
            _ => return Err(format!("{what} is saved as .tif, .tiff or .csv")),
        };
        let bytes = self.map_bytes(map, csv)?;
        std::fs::write(path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(format!("Saved {}", path.display()))
    }

    /// The surface humidity map's bytes, as [`Session::export_surface_humidity`] writes them: the marked TIFF, or CSV
    /// text with `csv`'s separator.
    pub fn surface_humidity_bytes(&self, csv: Option<plain::CsvSeparator>) -> Result<Vec<u8>, String> {
        self.map_bytes(plain::Map::SurfaceHumidity, csv)
    }

    /// The fRsi map's bytes, as [`Session::export_frsi`] writes them.
    pub fn frsi_bytes(&self, csv: Option<plain::CsvSeparator>) -> Result<Vec<u8>, String> {
        self.map_bytes(plain::Map::Frsi, csv)
    }

    fn map_bytes(&self, map: plain::Map, csv: Option<plain::CsvSeparator>) -> Result<Vec<u8>, String> {
        let values = if map == plain::Map::Frsi { self.frsi_map()? } else { self.surface_humidity_map()? };
        match csv {
            None => plain::map_tiff_bytes(&values, map),
            Some(sep) => plain::csv_bytes(&values, sep),
        }
        .map_err(|e| e.to_string())
    }

    /// The inside air's relative humidity (%) at pixel (`x`, `y`)'s surface, from the temperature shown there; `None`
    /// without a climate or a temperature in the formula's range.
    pub fn surface_humidity_at(&self, x: usize, y: usize) -> Option<f64> {
        self.climate()?.surface_humidity_pct(f64::from(self.temperature_at(x, y)?))
    }

    /// The temperature factor at pixel (`x`, `y`)'s surface; `None` without the outside temperature or a
    /// temperature there.
    pub fn frsi_at(&self, x: usize, y: usize) -> Option<f64> {
        self.building()?.frsi(f64::from(self.temperature_at(x, y)?))
    }
}

/// "dew point 9.3 °C", or why there is none.
pub fn dew_point_text(c: &Climate) -> String {
    match c.dew_point_c() {
        Some(d) => format!("dew point {d:.1} °C"),
        None => format!("dew point below {} °C, outside the formula's range", planck_thermogram::humidity::LOWEST_C),
    }
}

/// What the critical temperature comes from: "80 % surface humidity" and, with one, "fRsi 0.7".
pub fn criteria_text(b: &Building) -> String {
    let mut parts =
        vec![if b.limits.humidity_pct >= 100.0 { "the dew point".to_owned() } else { format!("{} % surface humidity", b.limits.humidity_pct) }];
    if let (Some(f), Some(_)) = (b.limits.frsi, b.outside_c) {
        parts.push(format!("fRsi {f}"));
    }
    parts.join(" or ")
}

/// Where a climate came from, as the report says it: "given by hand", or "from the sensor log NAME".
fn source(from: Option<&str>) -> String {
    from.map_or_else(|| "given by hand".to_owned(), |f| format!("from {f}"))
}

/// The report's line for the climate, its temperatures in `unit`: "Inside climate: 20.0 °C, 50 % (given by hand),
/// dew point 9.3 °C"; `from` where it didn't come by hand ("the sensor log NAME").
pub fn report_text(c: &Climate, unit: planck_thermogram::Unit, from: Option<&str>) -> String {
    #[allow(clippy::cast_possible_truncation)]
    let t = |v: f64| unit.format(Some(v as f32));
    let dew = match c.dew_point_c() {
        Some(d) => format!("dew point {}", t(d)),
        None => format!("dew point below {}, outside the formula's range", t(planck_thermogram::humidity::LOWEST_C)),
    };
    // To 0.1 %, never rounded to 0 (which isn't a climate) nor up to 100 (saturated air) when it isn't.
    let rh = match c.humidity_pct {
        h if h < 0.1 => "below 0.1".to_owned(),
        h if h < 100.0 && h > 99.9 => "above 99.9".to_owned(),
        h => format!("{h:.1}").trim_end_matches('0').trim_end_matches('.').to_owned(),
    };
    format!("Inside climate: {}, {rh} % ({}), {dew}", t(c.air_c), source(from))
}

/// The report's lines after the climate's, temperatures in `unit`: the outside air and the minimum fRsi ("Outside
/// air: 0.0 °C, minimum fRsi 0.63"), and, where the surfaces at risk are shown (`shown`), what the cyan marks
/// ("Surfaces at risk, in cyan: at or below 12.6 °C (80 % surface humidity)").
pub fn report_risk_lines(b: &Building, shown: bool, unit: planck_thermogram::Unit, from: Option<&str>) -> Vec<String> {
    #[allow(clippy::cast_possible_truncation)]
    let t = |v: f64| unit.format(Some(v as f32));
    let mut lines = Vec::new();
    if let Some(e) = b.outside_c {
        let min = b.frsi_min().map(|f| format!(", minimum fRsi {f:.2}")).unwrap_or_default();
        lines.push(format!("Outside air: {} ({}){min}", t(e), source(from)));
    }
    if shown && let Some(c) = b.critical_c() {
        lines.push(format!("Surfaces at risk, in cyan: at or below {} ({})", t(c), criteria_text(b)));
    }
    lines
}

/// As an analysis saves it, and as `inspect` writes it with the dew point (`dewPoint`, null where none). `from`
/// only where it didn't come by hand: an analysis without stays as an older planck reads it.
pub fn to_json(c: &Climate, outside_c: Option<f64>, from: Option<&str>) -> Value {
    let mut v = json!({ "air": c.air_c, "humidity": c.humidity_pct });
    if let Some(o) = v.as_object_mut() {
        if let Some(e) = outside_c {
            o.insert("outside".to_owned(), json!(e));
        }
        if let Some(f) = from {
            o.insert("from".to_owned(), json!(f));
        }
    }
    v
}

/// The longest `from` an analysis may give (a name, not a text).
pub const MAX_FROM: usize = 300;

/// A character a name on one line can't hold: a control character or a line or paragraph separator.
pub(crate) fn breaks_line(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// The risk settings as an analysis saves them; `None` where they are the defaults.
pub fn risk_to_json(limits: &Limits, show: bool) -> Option<Value> {
    (*limits != Limits::default() || show).then(|| json!({ "humidity": limits.humidity_pct, "frsi": limits.frsi, "show": show }))
}

/// Everything `inspect` tells: the climate as saved, its dew point, the minimum fRsi as EN ISO 13788 works it out (with the outside
/// temperature), the limits, the critical temperature and whether the surfaces at risk are shown.
pub fn inspect_json(b: &Building, show: bool, from: Option<&str>) -> Value {
    json!({
        "from": from,
        "air": b.climate.air_c,
        "humidity": b.climate.humidity_pct,
        "dewPoint": b.climate.dew_point_c(),
        "outside": b.outside_c,
        "frsiMin": b.frsi_min(),
        "risk": { "humidity": b.limits.humidity_pct, "frsi": b.limits.frsi, "critical": b.critical_c(), "show": show },
    })
}

/// A climate as an analysis gives it: the inside air, the outside temperature and where it came from.
type Given = (Climate, Option<f64>, Option<String>);

/// As an analysis gives it: the climate, the outside temperature and where it came from.
pub(crate) fn from_json(v: Option<&Value>) -> Result<Option<Given>, String> {
    let o: &Map<String, Value> = match v {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(o)) => o,
        Some(_) => return Err("climate: an object, as {\"air\": 20, \"humidity\": 50}".to_owned()),
    };
    if let Some(k) = o.keys().find(|k| !crate::analysis::keys::CLIMATE.contains(&k.as_str())) {
        return Err(format!("climate: {k:?} is not one of {}", crate::analysis::keys::CLIMATE.join(", ")));
    }
    let number = |key: &str| o.get(key).and_then(Value::as_f64).ok_or_else(|| format!("climate: {key} is a number"));
    let c = Climate::new(number("air")?, number("humidity")?).map_err(|e| format!("climate: {e}"))?;
    let outside = match o.get("outside") {
        None | Some(Value::Null) => None,
        Some(_) => Some(building::check_outside(&c, number("outside")?).map_err(|e| format!("climate: {e}"))?),
    };
    let from = match o.get("from") {
        None | Some(Value::Null) => None,
        Some(Value::String(f)) if !f.trim().is_empty() && f.chars().count() <= MAX_FROM && !f.chars().any(breaks_line) => Some(f.clone()),
        Some(_) => return Err(format!("climate: from is a name of at most {MAX_FROM} characters on one line")),
    };
    Ok(Some((c, outside, from)))
}

/// The risk settings as an analysis gives them (each left out: the default).
pub(crate) fn risk_from_json(v: Option<&Value>) -> Result<Option<(Limits, bool)>, String> {
    let o: &Map<String, Value> = match v {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(o)) => o,
        Some(_) => return Err("risk: an object, as {\"humidity\": 80, \"frsi\": null, \"show\": true}".to_owned()),
    };
    if let Some(k) = o.keys().find(|k| !crate::analysis::keys::RISK.contains(&k.as_str())) {
        return Err(format!("risk: {k:?} is not one of {}", crate::analysis::keys::RISK.join(", ")));
    }
    let humidity = match o.get("humidity") {
        None => building::HUMIDITY_LIMIT_PCT,
        Some(v) => v.as_f64().ok_or("risk: humidity is a number")?,
    };
    let frsi = match o.get("frsi") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_f64().ok_or("risk: frsi is a number or null")?),
    };
    let show = match o.get("show") {
        None => false,
        Some(v) => v.as_bool().ok_or("risk: show is true or false")?,
    };
    Ok(Some((Limits::new(humidity, frsi).map_err(|e| format!("risk: {e}"))?, show)))
}

/// The climate with the outside temperature and the risk settings, as a snapshot of the analysis keeps them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Saved {
    climate: Climate,
    outside_c: Option<f64>,
    from: Option<String>,
    limits: Limits,
    show: bool,
}

impl Saved {
    pub(crate) fn of(doc: &crate::Doc) -> Option<Saved> {
        Some(Saved { climate: doc.climate?, outside_c: doc.outside_c, from: doc.climate_from.clone(), limits: doc.limits, show: doc.show_risk })
    }

    /// Puts `saved` (none: no climate) into `doc`.
    pub(crate) fn put(saved: Option<Saved>, doc: &mut crate::Doc) {
        let s = saved.map_or((None, None, None, Limits::default(), false), |s| (Some(s.climate), s.outside_c, s.from, s.limits, s.show));
        (doc.climate, doc.outside_c, doc.climate_from, doc.limits, doc.show_risk) = s;
    }

    /// As an analysis gives them (`climate` and `risk`): risk settings only with a climate.
    pub(crate) fn from_json(climate: Option<&Value>, risk: Option<&Value>) -> Result<Option<Saved>, String> {
        let risk = risk_from_json(risk)?;
        match from_json(climate)? {
            Some((climate, outside_c, from)) => {
                let (limits, show) = risk.unwrap_or_default();
                Ok(Some(Saved { climate, outside_c, from, limits, show }))
            }
            None if risk.is_some() => Err("risk: only with a climate".to_owned()),
            None => Ok(None),
        }
    }
}
