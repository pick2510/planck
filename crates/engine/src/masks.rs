//! The emissivity mask: regions of the image read with their own parameters (an emissivity, and a reflected
//! temperature or distance where given), for surfaces that differ from the rest of the scene. They give no readings
//! of their own: they make the picture ([`crate::Picture`]), which the image's statistics, the colour scale, the
//! pointer and every measurement without local parameters read. A measurement's own local parameters win over the
//! mask where both cover a pixel; where regions overlap, the one listed last wins (`docs/measurements.md`, Emissivity
//! mask; saved as the analysis's `mask`, `docs/analysis.md`).

use planck_thermogram::{Measurement, RegionParameters, Shape, measure};
use serde_json::{Map, Value};

use crate::analysis::short;
use crate::{RegionChange, Session};

/// At most this many regions in a mask.
pub const MAX_MASK: usize = 100;

/// A region as `mask.add` gives it.
#[derive(Debug, Clone, PartialEq)]
pub struct MaskItem {
    pub name: Option<String>,
    pub shape: Shape,
    pub change: RegionChange,
}

impl Session {
    /// Adds regions to the mask, after those there, in the order given. Each is a box, ellipse or polygon on the image
    /// with parameters that change something (an emissivity, a reflected temperature, or a distance where the file
    /// models the atmosphere); named as given (unique among the mask's, ignoring case) or `M1`, `M2`, ….
    pub fn add_mask(&mut self, items: Vec<MaskItem>) -> Result<String, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        if items.is_empty() {
            return Err("give at least one region".to_owned());
        }
        if doc.mask.len().saturating_add(items.len()) > MAX_MASK {
            return Err(format!("at most {MAX_MASK} mask regions"));
        }
        let mut mask = doc.mask.clone();
        let mut names = Vec::new();
        for item in &items {
            let parameters = self.mask_parameters(None, &item.change)?;
            let shape = self.mask_shape(&item.shape)?;
            let label = match &item.name {
                Some(n) => free_name(&mask, n, None)?,
                None => default_name(&mask),
            };
            names.push(label.clone());
            mask.push(Measurement { label, shape, parameters: Some(parameters) });
        }
        self.check_room(&items.iter().map(|i| &i.shape).collect::<Vec<_>>(), None)?;
        self.doc_mut()?.mask = mask;
        Ok(format!("Added {} to the mask", names.join(", ")))
    }

    /// Changes mask region `index`: what is given of its name, shape and parameters (a parameter `Some(None)` goes
    /// back to the image's; at least one that changes something stays).
    pub fn set_mask(&mut self, index: usize, name: Option<&str>, shape: Option<Shape>, change: &RegionChange) -> Result<String, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let old = doc.mask.get(index).ok_or_else(|| format!("no mask region {}", index.saturating_add(1)))?;
        let mut new = old.clone();
        if let Some(n) = name {
            new.label = free_name(&doc.mask, n, Some(index))?;
        }
        if let Some(s) = shape {
            new.shape = self.mask_shape(&s)?;
            if new.shape != old.shape {
                self.check_room(&[&new.shape], None)?;
            }
        }
        if !change.is_empty() {
            new.parameters = Some(self.mask_parameters(old.parameters, change)?);
        }
        let msg = match new.parameters {
            Some(p) if new != *old => format!("Mask region {}: {}", new.label, crate::region_params_text(&p)),
            _ => String::new(),
        };
        if let Some(m) = self.doc_mut()?.mask.get_mut(index) {
            *m = new;
        }
        Ok(msg)
    }

    pub fn remove_mask(&mut self, index: usize) -> Result<String, String> {
        let doc = self.doc_mut()?;
        if index >= doc.mask.len() {
            return Err(format!("no mask region {}", index.saturating_add(1)));
        }
        let m = doc.mask.remove(index);
        Ok(format!("Removed {} from the mask", m.label))
    }

    /// Makes measurement `index` a mask region: its shape (a box, ellipse or polygon), its name, and `change` over
    /// its local parameters (without any, the image's emissivity, to be changed). Unless `keep`, the measurement goes
    /// (with what goes with it, as [`Session::remove_measurement`] says).
    pub fn mask_from_measurement(&mut self, index: usize, change: &RegionChange, keep: bool) -> Result<String, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let m = doc.measurements.get(index).ok_or_else(|| format!("no measurement {}", index.saturating_add(1)))?.clone();
        let r = radiometry(self)?;
        let mut parameters = m.parameters.unwrap_or_default();
        // A distance that changes nothing in this file (no atmosphere model) isn't taken: the mask would refuse it.
        if !r.models_atmosphere() {
            parameters.distance_m = None;
        }
        // Something that acts: the image's emissivity, where none is given and the measurement has none.
        if change.emissivity.is_none() && parameters.emissivity.is_none() && !crate::acts(&parameters, &r) {
            parameters.emissivity = Some(r.emissivity);
        }
        let parameters = self.mask_parameters(Some(parameters), change)?;
        let shape = self.mask_shape(&m.shape)?;
        let mask = &doc.mask;
        if mask.len() >= MAX_MASK {
            return Err(format!("at most {MAX_MASK} mask regions"));
        }
        // Its name where no region has it, else the next free one.
        let label = free_name(mask, &m.display_label(), None).unwrap_or_else(|_| default_name(mask));
        if keep {
            self.check_room(&[&shape], None)?;
        }
        let text = crate::region_params_text(&parameters);
        self.doc_mut()?.mask.push(Measurement { label: label.clone(), shape, parameters: Some(parameters) });
        if keep {
            return Ok(format!("Added {label} to the mask ({text})"));
        }
        let removed = self.remove_measurement(index)?;
        Ok(format!("{removed}; {label} is in the mask ({text})"))
    }

    /// The mask region `name` names (ignoring case).
    pub fn find_mask(&self, name: &str) -> Result<usize, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let lower = name.trim().to_lowercase();
        doc.mask.iter().position(|m| m.label.to_lowercase() == lower).ok_or_else(|| format!("no mask region {}", short(format!("{name:?}"))))
    }

    /// `old` with `change`, checked: a radiometric file, values in range, and something that acts on this file.
    fn mask_parameters(&self, old: Option<RegionParameters>, change: &RegionChange) -> Result<RegionParameters, String> {
        let r = radiometry(self)?;
        let mut p = old.unwrap_or_default();
        if let Some(v) = change.emissivity {
            p.emissivity = v;
        }
        if let Some(v) = change.reflected {
            p.reflected_c = v;
        }
        if let Some(v) = change.distance {
            p.distance_m = v;
        }
        if let Some(problem) = p.problem(&r) {
            return Err(problem);
        }
        if !crate::acts(&p, &r) {
            return Err(if p.distance_m.is_some() {
                "a mask region needs an emissivity or a reflected temperature (a distance changes nothing in this file)".to_owned()
            } else {
                "a mask region needs an emissivity or a reflected temperature".to_owned()
            });
        }
        Ok(p)
    }

    /// `shape` checked as a mask region's: a box, ellipse or polygon on the image, holding a pixel's centre.
    fn mask_shape(&self, shape: &Shape) -> Result<Shape, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        if !matches!(shape, Shape::Area { .. } | Shape::Ellipse { .. } | Shape::Polygon { .. }) {
            return Err("a mask region is a box, an ellipse or a polygon".to_owned());
        }
        crate::check_placed(&doc.t, shape)?;
        let (w, h) = (doc.t.width(), doc.t.height());
        let mut any = false;
        Measurement { label: String::new(), shape: shape.clone(), parameters: None }.for_each_pixel(&doc.t, |x, y| any |= x < w && y < h);
        if !any {
            return Err("the region holds no pixel's centre".to_owned());
        }
        Ok(shape.clone())
    }
}

/// The file's parameters, for a radiometric file.
fn radiometry(s: &Session) -> Result<planck_thermogram::Radiometry, String> {
    let doc = s.doc().ok_or("no file is open")?;
    doc.t
        .metadata
        .radiometry
        .filter(|_| doc.t.is_radiometric())
        .ok_or_else(|| "an emissivity mask needs a radiometric file (this one holds temperatures already)".to_owned())
}

/// `name` checked as a measurement's is, and unique among the mask's regions (ignoring case) but for `except`.
fn free_name(mask: &[Measurement], name: &str, except: Option<usize>) -> Result<String, String> {
    let name = measure::check_name(name)?;
    let lower = name.to_lowercase();
    if mask.iter().enumerate().any(|(i, m)| Some(i) != except && m.label.to_lowercase() == lower) {
        return Err(format!("the mask already has a region {}", short(format!("{name:?}"))));
    }
    Ok(name)
}

/// The next free `M1`, `M2`, ….
fn default_name(mask: &[Measurement]) -> String {
    (1..).map(|k| format!("M{k}")).find(|n| !mask.iter().any(|m| m.label.eq_ignore_ascii_case(n))).unwrap_or_default()
}

/// The mask as an analysis saves it: each region's name, shape and parameters (only those it gives).
pub(crate) fn to_json(mask: &[Measurement]) -> Value {
    Value::Array(
        mask.iter()
            .map(|m| {
                let mut o = Map::new();
                o.insert("name".to_owned(), Value::String(m.label.clone()));
                o.insert("shape".to_owned(), crate::analysis::shape_json(&m.shape));
                o.insert("parameters".to_owned(), Value::Object(m.parameters.map(|p| crate::analysis::region_params_json(&p)).unwrap_or_default()));
                Value::Object(o)
            })
            .collect(),
    )
}

/// The mask an analysis holds, checked against the open file as `mask.add` checks it (none when it has none).
pub(crate) fn from_json(s: &Session, v: Option<&Value>) -> Result<Vec<Measurement>, String> {
    let Some(v) = v.filter(|v| !v.is_null()) else { return Ok(Vec::new()) };
    let items = v.as_array().ok_or("mask: a list is required")?;
    if items.len() > MAX_MASK {
        return Err(format!("mask: at most {MAX_MASK} regions"));
    }
    let mut out: Vec<Measurement> = Vec::with_capacity(items.len());
    for item in items {
        let o = item.as_object().ok_or_else(|| format!("mask: objects, not {}", short(item)))?;
        if let Some(k) = o.keys().find(|k| !crate::analysis::keys::MASK.contains(&k.as_str())) {
            return Err(format!("mask: unknown key {}", short(format!("{k:?}"))));
        }
        let name = o.get("name").and_then(Value::as_str).ok_or("mask: each region needs a name")?;
        let label = free_name(&out, name, None).map_err(|e| format!("mask: {e}"))?;
        let shape = crate::analysis::parse_shape(o.get("shape").ok_or("mask: each region needs a shape")?).map_err(|e| format!("mask: {e}"))?;
        let shape = s.mask_shape(&shape).map_err(|e| format!("mask: {}: {e}", short(name)))?;
        let p = o.get("parameters").and_then(Value::as_object).ok_or_else(|| format!("mask: {} needs its parameters", short(name)))?;
        if let Some(k) = p.keys().find(|k| !crate::analysis::keys::MEASUREMENT_PARAMETERS.contains(&k.as_str())) {
            return Err(format!("mask: unknown parameter {}", short(format!("{k:?}"))));
        }
        let number = |key: &str| match p.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => {
                v.as_f64().filter(|v| v.is_finite()).map(|v| Some(Some(v))).ok_or_else(|| format!("mask: {}'s parameters: numbers only", short(name)))
            }
        };
        let change = RegionChange { emissivity: number("emissivity")?, reflected: number("reflected")?, distance: number("distance")? };
        let parameters = s.mask_parameters(None, &change).map_err(|e| format!("mask: {}: {e}", short(name)))?;
        out.push(Measurement { label, shape, parameters: Some(parameters) });
    }
    Ok(out)
}
