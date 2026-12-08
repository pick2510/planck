//! Where a measurement's parameters come from: each one it is read with, and whether that is the file's, changed in
//! planck (by hand or by a saved analysis), or its local one; and for a measurement without local parameters, the
//! measurements whose local parameters part of it is read with (the picture's, [`crate::Picture`]).

use planck_thermogram::{Radiometry, Unit};
use serde::Serialize;

use std::sync::Arc;

use crate::Session;

/// Where a parameter's value comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// As the file stores it.
    File,
    /// The image's, changed from the file's (by hand, a command or a saved analysis).
    Changed,
    /// The measurement's local parameter.
    Local,
}

/// One parameter a measurement is read with.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Parameter {
    /// Its name as `params.set` takes it: `emissivity`, `distance`, `air`, `humidity`, `reflected`, `window`.
    pub name: &'static str,
    /// Its value, as `params.set` takes it (distance in m, temperatures in °C, humidity in %, the window's
    /// transmission as a fraction).
    pub value: f64,
    pub source: Source,
    /// The file's value, where it was changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<f64>,
}

/// The parameters a measurement's reading is worked out with, and where each comes from.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Provenance {
    pub parameters: Vec<Parameter>,
    /// The measurements (by name) whose local parameters part of this one is read with: it has none of its own,
    /// and covers pixels the picture reads with theirs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub partly_local: Vec<String>,
}

/// The parameters that act on the file, by name, as `params.set` takes them (the atmosphere's only with an
/// atmosphere model).
fn values(r: &Radiometry) -> Vec<(&'static str, f64)> {
    let mut v = vec![("emissivity", r.emissivity)];
    if r.models_atmosphere() {
        v.extend([("distance", r.distance_m), ("air", r.atmosphere_c), ("humidity", crate::analysis::percent(r.humidity))]);
    }
    v.extend([("reflected", r.reflected_c), ("window", r.window_transmission)]);
    v
}

/// The same number, a `NaN` the same as another.
fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

impl Session {
    /// Where measurement `index`'s parameters come from; `None` without such a measurement or where the file holds
    /// finished temperatures (no parameters to read with). For many measurements, take [`Session::provenances`] once:
    /// each call here checks the cache against a copy of the measurements.
    pub fn provenance(&self, index: usize) -> Option<Provenance> {
        self.provenances().get(index).cloned().flatten()
    }

    /// Where each measurement's parameters come from, in the order shown ([`Session::provenance`]); worked out again
    /// only when the file, its parameters, the measurements or the uncertainties change (the viewer asks every frame).
    pub fn provenances(&self) -> Arc<[Option<Provenance>]> {
        let Some(doc) = self.doc() else { return Arc::from([]) };
        let key = self.readings_key(doc);
        if let Some((k, p)) = self.provenance.borrow().as_ref()
            && *k == key
        {
            return Arc::clone(p);
        }
        let all: Arc<[Option<Provenance>]> = (0..doc.measurements.len()).map(|i| self.work_out(i)).collect();
        *self.provenance.borrow_mut() = Some((key, Arc::clone(&all)));
        all
    }

    /// The measurement whose local parameters pixel (`x`, `y`) is read with, by its name: `None` where it is read
    /// with the file's (or the parameters given for the image).
    pub fn local_parameters_at(&self, x: usize, y: usize) -> Option<String> {
        let Some(crate::ReadBy::Picture(pic)) = self.picture() else { return None };
        let &(i, _) = pic.owner_at(x, y)?;
        self.doc()?.measurements.get(i).map(crate::Measurement::display_label)
    }

    fn work_out(&self, index: usize) -> Option<Provenance> {
        let doc = self.doc()?;
        let m = doc.measurements.get(index)?;
        let r = doc.t.metadata.radiometry.filter(|_| doc.t.is_radiometric())?;
        // Its local parameters where they give an image (else it reads the picture, as one without).
        let local = m.parameters.filter(|p| !p.is_empty()).filter(|_| self.local_image(m));
        let file = doc.file_radiometry.map(|f| values(&f));
        let parameters = values(&local.map_or(r, |p| p.applied_to(r)))
            .into_iter()
            .map(|(name, value)| {
                let given = local.is_some_and(|p| match name {
                    "emissivity" => p.emissivity.is_some(),
                    "reflected" => p.reflected_c.is_some(),
                    "distance" => p.distance_m.is_some(),
                    _ => false,
                });
                let was = file.as_ref().and_then(|f| f.iter().find(|(n, _)| *n == name)).map(|(_, v)| *v);
                match (given, was) {
                    (true, _) => Parameter { name, value, source: Source::Local, file: None },
                    (false, Some(w)) if !same(w, value) => Parameter { name, value, source: Source::Changed, file: Some(w) },
                    _ => Parameter { name, value, source: Source::File, file: None },
                }
            })
            .collect();
        let partly_local = match local {
            Some(_) => Vec::new(),
            None => self.local_owners(m).into_iter().filter_map(|i| doc.measurements.get(i)).map(|o| o.display_label()).collect(),
        };
        Some(Provenance { parameters, partly_local })
    }
}

/// A parameter's value as shown: temperatures in `unit`.
fn shown(p: &Parameter, value: f64, unit: Unit) -> String {
    #[allow(clippy::cast_possible_truncation)] // shown as a temperature is
    match p.name {
        "emissivity" | "window" => format!("{value:.3}"),
        "distance" => format!("{value:.2} m"),
        "humidity" => format!("{value:.0} %"),
        _ => unit.format(Some(value as f32)),
    }
}

/// The provenance in words, for a hover text: only what isn't the file's, as "Read with the file's parameters,
/// except emissivity 0.300 (local), air temperature 22.0 °C (changed from the file's 20.0 °C)", and the measurements
/// whose local parameters part of it is read with.
pub fn text(p: &Provenance, unit: Unit) -> String {
    let label = |name: &str| {
        match name {
            "air" => "air temperature",
            "humidity" => "relative humidity",
            "reflected" => "reflected temperature",
            "window" => "window transmission",
            other => other,
        }
        .to_owned()
    };
    let parts: Vec<String> = p
        .parameters
        .iter()
        .filter_map(|q| {
            let from = match (q.source, q.file) {
                (Source::Local, _) => "local".to_owned(),
                (Source::Changed, Some(f)) => format!("changed from the file's {}", shown(q, f, unit)),
                (Source::Changed, None) => "changed".to_owned(),
                (Source::File, _) => return None,
            };
            Some(format!("{} {} ({from})", label(q.name), shown(q, q.value, unit)))
        })
        .collect();
    let any_file = p.parameters.iter().any(|q| q.source == Source::File);
    let mut s = match (parts.is_empty(), any_file) {
        (true, _) => "Read with the file's parameters".to_owned(),
        (false, true) => format!("Read with the file's parameters, except {}", parts.join(", ")),
        (false, false) => format!("Read with {}", parts.join(", ")),
    };
    if !p.partly_local.is_empty() {
        let joint = if parts.is_empty() || !any_file { ", except" } else { ", and" };
        s.push_str(&format!("{joint} where the local parameters of {} cover it", p.partly_local.join(", ")));
    }
    s
}
