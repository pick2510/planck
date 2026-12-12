//! The measurements' physical size (`docs/measurements.md`, Size): the lens's field of view and the distance to the
//! object, each from the file or given by hand, and each measurement's length or area in metres.

use planck_thermogram::size::{self, Size};
use serde_json::{Map, Value, json};

use crate::{Doc, Session};

/// The field of view and the distance given by hand (`None`: the file's).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SizeSet {
    /// Degrees, horizontal.
    pub fov_deg: Option<f64>,
    /// Metres; only where the distance is not a parameter of the file ([`distance_is_parameter`]).
    pub distance_m: Option<f64>,
}

impl SizeSet {
    pub fn is_empty(&self) -> bool {
        self.fov_deg.is_none() && self.distance_m.is_none()
    }
}

/// Where a value comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The file stores it.
    File,
    /// Given by hand.
    Hand,
    /// The image's object distance, a parameter of the file (as set, perhaps by hand).
    Parameter,
    /// The measurement's own distance, one of its local parameters.
    Measurement,
}

impl Source {
    /// As written: `"file"`, `"hand"`, `"parameter"`, `"measurement"`.
    pub fn id(self) -> &'static str {
        match self {
            Source::File => "file",
            Source::Hand => "hand",
            Source::Parameter => "parameter",
            Source::Measurement => "measurement",
        }
    }
}

/// How large one pixel is on the object, and from what.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scale {
    pub fov_deg: f64,
    pub fov_from: Source,
    pub distance_m: f64,
    pub distance_from: Source,
    /// Metres one pixel covers.
    pub pixel_m: f64,
}

/// One measurement's size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeasuredSize {
    pub size: Size,
    pub scale: Scale,
    /// The pixel's width (m), the length (m) or the area (m²).
    pub metres: f64,
}

/// Whether the object distance is one of the file's parameters (it corrects for the atmosphere): then it is set as a
/// parameter, and a distance by hand is refused.
pub fn distance_is_parameter(doc: &Doc) -> bool {
    doc.t.is_radiometric() && doc.t.metadata.radiometry.is_some_and(|r| r.models_atmosphere())
}

/// The scale with `own`, a measurement's own distance, if it has one.
fn scale_of(doc: &Doc, own: Option<f64>) -> Result<Scale, String> {
    // Its pixels are angles of an equirectangular grid: a lens's scale, flat across the image, would be wrong.
    if planck_thermogram::stitch::is_panorama(&doc.t) {
        return Err("sizes aren't measured on a panorama: measure on one of its frames".to_owned());
    }
    let (fov_deg, fov_from) = match (doc.size.fov_deg, doc.t.metadata.field_of_view_deg) {
        (Some(v), _) => (v, Source::Hand),
        // As short as the 32-bit float it is stored as (40.974026°, not 40.97402572631836°).
        (None, Some(v)) => (format!("{v}").parse().unwrap_or(f64::from(v)), Source::File),
        (None, None) => return Err("the file stores no field of view: give it by hand".to_owned()),
    };
    let stored = doc.t.metadata.radiometry.map(|r| r.distance_m);
    let (distance_m, distance_from) = if distance_is_parameter(doc) {
        match (own, stored) {
            (Some(d), _) => (d, Source::Measurement),
            (None, Some(d)) => (d, Source::Parameter),
            (None, None) => return Err("the file stores no object distance".to_owned()),
        }
    } else {
        match (doc.size.distance_m, stored) {
            (Some(d), _) => (d, Source::Hand),
            (None, Some(d)) => (d, Source::File),
            (None, None) => return Err("the file stores no object distance: give it by hand".to_owned()),
        }
    };
    let pixel_m = size::pixel_size_m(fov_deg, distance_m, doc.t.width())?;
    Ok(Scale { fov_deg, fov_from, distance_m, distance_from, pixel_m })
}

impl Session {
    /// The image's scale (its own distance), or why there is none; `None` with no file open.
    pub fn scale(&self) -> Option<Result<Scale, String>> {
        self.doc.as_ref().map(|d| scale_of(d, None))
    }

    /// Each measurement's size, with its own distance where it has one, or why it has none.
    pub fn sizes(&self) -> Vec<Result<MeasuredSize, String>> {
        let Some(doc) = self.doc.as_ref() else { return Vec::new() };
        doc.measurements
            .iter()
            .map(|m| {
                let scale = scale_of(doc, m.parameters.and_then(|p| p.distance_m))?;
                let size = Size::of(&m.shape, doc.t.width(), doc.t.height());
                Ok(MeasuredSize { size, scale, metres: size.metres(scale.pixel_m) })
            })
            .collect()
    }

    /// Sets the field of view and the distance by hand (`Some(None)`: back to the file's; `None`: left as it is).
    pub fn set_size(&mut self, fov: Option<Option<f64>>, distance: Option<Option<f64>>) -> Result<String, String> {
        let doc = self.doc_mut()?;
        let mut new = doc.size;
        if let Some(f) = fov {
            new.fov_deg = f.map(size::check_fov).transpose()?;
        }
        if let Some(d) = distance {
            if d.is_some() && distance_is_parameter(doc) {
                return Err("the object distance is one of this file's parameters: set it as one (it corrects the temperatures too)".to_owned());
            }
            new.distance_m = d.map(size::check_distance).transpose()?;
        }
        doc.size = new;
        Ok(match scale_of(doc, None) {
            Ok(s) => format!("One pixel is {} across at {} m (field of view {}°)", size::format_length(s.pixel_m), s.distance_m, s.fov_deg),
            Err(e) => format!("No size: {e}"),
        })
    }
}

/// The hand values as an analysis saves them; `None` when there are none.
pub fn to_json(set: &SizeSet) -> Option<Value> {
    if set.is_empty() {
        return None;
    }
    let mut o = Map::new();
    if let Some(f) = set.fov_deg {
        o.insert("fov".to_owned(), json!(f));
    }
    if let Some(d) = set.distance_m {
        o.insert("distance".to_owned(), json!(d));
    }
    Some(Value::Object(o))
}

/// The hand values as an analysis gives them, checked against the open file.
pub(crate) fn from_json(v: Option<&Value>, doc: &Doc) -> Result<SizeSet, String> {
    let o = match v {
        None | Some(Value::Null) => return Ok(SizeSet::default()),
        Some(Value::Object(o)) => o,
        Some(_) => return Err("size: an object, as {\"fov\": 24}".to_owned()),
    };
    if let Some(k) = o.keys().find(|k| !crate::analysis::keys::SIZE.contains(&k.as_str())) {
        return Err(format!("size: {k:?} is not one of {}", crate::analysis::keys::SIZE.join(", ")));
    }
    let number = |key: &str| -> Result<Option<f64>, String> {
        match o.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v.as_f64().map(Some).ok_or_else(|| format!("size: {key} is a number")),
        }
    };
    let fov_deg = number("fov")?.map(size::check_fov).transpose().map_err(|e| format!("size: {e}"))?;
    let distance_m = number("distance")?.map(size::check_distance).transpose().map_err(|e| format!("size: {e}"))?;
    if distance_m.is_some() && distance_is_parameter(doc) {
        return Err("size: it gives a distance, but this file's distance is one of its parameters".to_owned());
    }
    Ok(SizeSet { fov_deg, distance_m })
}

/// The image's scale as exports and `inspect` write it: its values and where they come from, or why there is none;
/// with what was given by hand (`byHand`), when anything was.
pub fn scale_json(scale: &Result<Scale, String>, set: &SizeSet) -> Value {
    let mut v = match scale {
        Ok(s) => json!({
            "fieldOfView": s.fov_deg,
            "fieldOfViewFrom": s.fov_from.id(),
            "distance": s.distance_m,
            "distanceFrom": s.distance_from.id(),
            "pixel": s.pixel_m,
        }),
        Err(reason) => json!({ "reason": reason }),
    };
    if let (Some(by_hand), Value::Object(o)) = (to_json(set), &mut v) {
        o.insert("byHand".to_owned(), by_hand);
    }
    v
}

/// One measurement's size as exports and `inspect` write it: its `pixel`, `length` (m) or `area` (m²), the pixel's
/// width and the distance it was worked out at; null without one.
pub fn size_json(size: &Result<MeasuredSize, String>) -> Value {
    match size {
        Ok(m) => {
            let mut o = Map::new();
            o.insert(m.size.id().to_owned(), json!(m.metres));
            o.insert("pixel".to_owned(), json!(m.scale.pixel_m));
            o.insert("distance".to_owned(), json!(m.scale.distance_m));
            o.insert("distanceFrom".to_owned(), json!(m.scale.distance_from.id()));
            Value::Object(o)
        }
        Err(_) => Value::Null,
    }
}

/// A measurement's size as read: "7.40 mm × 5.00 mm (37.0 mm²)" for a box, "21.4 mm" for a line, "37.1 mm²" for another
/// region, "one pixel 0.62 mm across" for a spot.
pub fn describe(m: &MeasuredSize, shape: &planck_thermogram::measure::Shape) -> String {
    use planck_thermogram::measure::Shape;
    let p = m.scale.pixel_m;
    match (m.size, shape) {
        (Size::Pixel, _) => format!("one pixel {} across", size::format_length(p)),
        (Size::Length(_), _) => size::format_length(m.metres),
        (Size::Area(_), Shape::Area { w, h, .. }) => format!(
            "{} × {} ({})",
            size::format_length(f64::from(w.abs()) * p),
            size::format_length(f64::from(h.abs()) * p),
            size::format_area(m.metres)
        ),
        (Size::Area(_), Shape::Ellipse { x1, y1, x2, y2 }) => format!(
            "{} × {} across ({})",
            size::format_length(f64::from((x2 - x1).abs()) * p),
            size::format_length(f64::from((y2 - y1).abs()) * p),
            size::format_area(m.metres)
        ),
        (Size::Area(_), _) => size::format_area(m.metres),
    }
}
