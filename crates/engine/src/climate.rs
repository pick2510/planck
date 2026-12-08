//! The inside air, given by hand for the open file: its dew point, and the relative humidity it has at each
//! pixel's surface (`docs/building.md`). Saved in the analysis as `climate`.

use planck_thermogram::humidity::Climate;
use serde_json::{Map, Value, json};

use crate::Session;

impl Session {
    /// Sets the inside air's temperature (°C) and relative humidity (%).
    pub fn set_climate(&mut self, air_c: f64, humidity_pct: f64) -> Result<String, String> {
        let c = Climate::new(air_c, humidity_pct)?;
        self.doc_mut()?.climate = Some(c);
        Ok(format!("Inside air {air_c} °C and {humidity_pct} %: {}", dew_point_text(&c)))
    }

    pub fn clear_climate(&mut self) -> Result<String, String> {
        let doc = self.doc_mut()?;
        if doc.climate.take().is_none() {
            return Err("no inside climate is given".to_owned());
        }
        Ok("Removed the inside climate".to_owned())
    }

    /// The inside climate given for the open file.
    pub fn climate(&self) -> Option<Climate> {
        self.doc.as_ref().and_then(|d| d.climate)
    }

    /// Each pixel's surface humidity (%), from the temperatures shown (`NaN` where there is none), as an image.
    pub fn surface_humidity_map(&self) -> Result<planck_thermogram::Thermogram, String> {
        let c = self.climate().ok_or("no inside climate is given (climate.set)")?;
        let picture = self.picture().ok_or("no file is open")?;
        let values = picture.celsius().iter().map(|&t| c.surface_humidity_pct(f64::from(t)).map_or(f32::NAN, |h| h as f32)).collect();
        planck_thermogram::Thermogram::new(picture.width(), picture.height(), values, planck_thermogram::SourceFormat::Tiff)
            .map_err(|e| e.to_string())
    }

    /// Saves the surface humidity map: a 32-bit float TIFF marked as planck's surface humidity map (never read as
    /// temperatures), or CSV text, in per cent.
    pub fn export_surface_humidity(
        &mut self,
        path: &std::path::Path,
        separator: Option<planck_thermogram::plain::CsvSeparator>,
    ) -> Result<String, String> {
        self.refuse_input(path)?;
        let csv = match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("tif" | "tiff") if separator.is_none() => None,
            Some("csv") => Some(separator.unwrap_or_default()),
            Some("tif" | "tiff") => return Err("separator: only for CSV (a .csv path)".to_owned()),
            _ => return Err("the surface humidity map is saved as .tif, .tiff or .csv".to_owned()),
        };
        let bytes = self.surface_humidity_bytes(csv)?;
        std::fs::write(path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(format!("Saved {}", path.display()))
    }

    /// The surface humidity map's bytes, as [`Session::export_surface_humidity`] writes them: the marked TIFF, or CSV
    /// text with `csv`'s separator.
    pub fn surface_humidity_bytes(&self, csv: Option<planck_thermogram::plain::CsvSeparator>) -> Result<Vec<u8>, String> {
        use planck_thermogram::plain;
        let map = self.surface_humidity_map()?;
        match csv {
            None => plain::map_tiff_bytes(&map, plain::Map::SurfaceHumidity),
            Some(sep) => plain::csv_bytes(&map, sep),
        }
        .map_err(|e| e.to_string())
    }

    /// The inside air's relative humidity (%) at pixel (`x`, `y`)'s surface, from the temperature shown there; `None`
    /// without a climate or a temperature in the formula's range.
    pub fn surface_humidity_at(&self, x: usize, y: usize) -> Option<f64> {
        self.climate()?.surface_humidity_pct(f64::from(self.temperature_at(x, y)?))
    }
}

/// "dew point 9.3 °C", or why there is none.
pub fn dew_point_text(c: &Climate) -> String {
    match c.dew_point_c() {
        Some(d) => format!("dew point {d:.1} °C"),
        None => format!("dew point below {} °C, outside the formula's range", planck_thermogram::humidity::LOWEST_C),
    }
}

/// The report's line for the climate, its temperatures in `unit`: "Inside climate: 20.0 °C, 50 % (given by hand),
/// dew point 9.3 °C".
pub fn report_text(c: &Climate, unit: planck_thermogram::Unit) -> String {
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
    format!("Inside climate: {}, {rh} % (given by hand), {dew}", t(c.air_c))
}

/// As an analysis saves it, and as `inspect` writes it with the dew point (`dewPoint`, null where none).
pub fn to_json(c: &Climate) -> Value {
    json!({ "air": c.air_c, "humidity": c.humidity_pct })
}

pub fn inspect_json(c: &Climate) -> Value {
    json!({ "air": c.air_c, "humidity": c.humidity_pct, "dewPoint": c.dew_point_c() })
}

/// As an analysis gives it.
pub(crate) fn from_json(v: Option<&Value>) -> Result<Option<Climate>, String> {
    let o: &Map<String, Value> = match v {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(o)) => o,
        Some(_) => return Err("climate: an object, as {\"air\": 20, \"humidity\": 50}".to_owned()),
    };
    if let Some(k) = o.keys().find(|k| !crate::analysis::keys::CLIMATE.contains(&k.as_str())) {
        return Err(format!("climate: {k:?} is not one of {}", crate::analysis::keys::CLIMATE.join(", ")));
    }
    let number = |key: &str| o.get(key).and_then(Value::as_f64).ok_or_else(|| format!("climate: {key} is a number"));
    Climate::new(number("air")?, number("humidity")?).map(Some).map_err(|e| format!("climate: {e}"))
}
