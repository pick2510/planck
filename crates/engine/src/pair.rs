//! A comparison kept with the analysis (`compare.keep`): the file compared, its registration and whether the
//! difference shows, saved in the file shown's analysis (its sidecar, or its project's copy) and opened again with
//! it; and the file shown's measurements read on the file compared, through the registration, with their change.
//!
//! Only a pair kept is saved: a comparison opened is not part of the analysis until it is kept, so browsing with one
//! open changes no file's analysis. A file whose analysis keeps a pair opens it in place of any comparison open (unless
//! it can't be opened, or holds another image than the one kept: then the comparison open stays); one without leaves
//! the comparison as it is.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use planck_thermogram::measure::{Measurement, Reading};
use planck_thermogram::register::Transform;
use serde_json::{Map, Value, json};

use crate::analysis::num;
use crate::{ReadingsKey, Session, file_name};

/// The keys a kept pair (`compare`) may hold, and its registration.
pub const KEYS: &[&str] = &["file", "fingerprint", "registration", "difference"];
pub const REGISTRATION_KEYS: &[&str] = &["dx", "dy", "angle", "scale"];

/// A comparison kept with the analysis.
#[derive(Debug, Clone, PartialEq)]
pub struct Pair {
    /// The file compared, as saved: relative to the file shown's folder with `/` where it can be, else absolute (in
    /// a browser, its name).
    pub file: String,
    /// [`planck_thermogram::Thermogram::fingerprint`] of the file compared as read: another image under its name is
    /// not opened as it.
    pub fingerprint: u64,
    /// How the object lies in it against the file shown (`None`: as they are).
    pub registration: Option<Transform>,
    /// The difference shows in place of it.
    pub difference: bool,
}

/// What the readings on the file compared are worked out from: both files' readings' keys, the comparison and its
/// registration.
pub(crate) type ComparedReadingsKey = (ReadingsKey, ReadingsKey, u64, [u32; 4]);

/// The readings of the file shown's measurements on the file compared, in their order (`None` where one reads no
/// pixel there).
pub type ComparedReadings = Arc<[Option<Reading>]>;

/// A kept pair as an analysis saves it.
pub(crate) fn to_json(p: &Pair) -> Value {
    json!({
        "file": p.file,
        "fingerprint": format!("fnv1a64:{:016x}", p.fingerprint),
        "registration": p.registration.map_or(Value::Null, |t| json!({
            "dx": num(t.dx), "dy": num(t.dy), "angle": num(t.angle_deg), "scale": num(t.scale),
        })),
        "difference": p.difference,
    })
}

/// A kept pair from an analysis (`None` without one); refused when malformed.
pub(crate) fn from_json(v: Option<&Value>) -> Result<Option<Pair>, String> {
    let Some(v) = v.filter(|v| !v.is_null()) else { return Ok(None) };
    let o = v.as_object().ok_or("compare: an object is required")?;
    if let Some(k) = o.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(format!("compare: unknown key {:?}", crate::analysis::short(k)));
    }
    let file =
        o.get("file").and_then(Value::as_str).filter(|f| !f.is_empty() && !f.contains('\0')).ok_or("compare: file (text) is required")?.to_owned();
    let fingerprint = o
        .get("fingerprint")
        .and_then(Value::as_str)
        .and_then(|f| f.strip_prefix("fnv1a64:"))
        .filter(|h| h.len() == 16)
        .and_then(|h| u64::from_str_radix(h, 16).ok())
        .ok_or("compare: fingerprint (fnv1a64:…) is required")?;
    let registration = match o.get("registration").filter(|r| !r.is_null()) {
        None => None,
        Some(r) => {
            let r = r.as_object().ok_or("compare: registration is an object or null")?;
            if let Some(k) = r.keys().find(|k| !REGISTRATION_KEYS.contains(&k.as_str())) {
                return Err(format!("compare: registration: unknown key {:?}", crate::analysis::short(k)));
            }
            #[allow(clippy::cast_possible_truncation)]
            let n = |k: &str| {
                r.get(k).and_then(Value::as_f64).map(|v| v as f32).ok_or_else(|| format!("compare: registration: {k} (a number) is required"))
            };
            let t = Transform { dx: n("dx")?, dy: n("dy")?, angle_deg: n("angle")?, scale: n("scale")? };
            if let Some(problem) = t.problem() {
                return Err(format!("compare: registration: {problem}"));
            }
            Some(t)
        }
    };
    let difference = match o.get("difference") {
        None => false,
        Some(d) => d.as_bool().ok_or("compare: difference is true or false")?,
    };
    Ok(Some(Pair { file, fingerprint, registration, difference }))
}

impl Session {
    /// The folder the file shown is in, which a kept pair's file is named from.
    fn shown_dir(&self) -> Option<PathBuf> {
        let doc = self.doc.as_ref()?;
        Some(doc.path.parent().map(Path::to_path_buf).unwrap_or_default())
    }

    /// The file compared as a kept pair names it; refused when its path isn't text (it couldn't be found again).
    fn pair_name(&self) -> Result<String, String> {
        let path = self.compared_path().ok_or("no file is compared")?;
        let dir = self.shown_dir().ok_or("no file is open")?;
        // The name saved must be text: one turned lossy would not be found again.
        let text = |p: &Path| p.to_str().map(str::to_owned);
        let refused = || format!("{}: a name that isn't text can't be kept (it would not be found again)", file_name(path));
        match self.files {
            crate::folder::Files::Memory(..) => text(Path::new(path.file_name().unwrap_or_default())).ok_or_else(refused),
            // Below the file shown's folder as spelled (a `..` in the folder itself and all): the rest of its path.
            crate::folder::Files::Disk(_) => match path.strip_prefix(&dir) {
                Ok(rest) if !dir.as_os_str().is_empty() && rest.components().all(|c| matches!(c, std::path::Component::Normal(_))) => rest
                    .components()
                    .map(|c| c.as_os_str().to_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()
                    .map(|v| v.join("/"))
                    .ok_or_else(refused),
                // Relative from the folder (`..` and the path's own parts) or the path itself.
                _ if text(path).is_some() => Ok(crate::project::written(&dir, path)),
                _ => Err(refused()),
            },
        }
    }

    /// The file a kept pair names; `None` without a file shown, or when a read guard refuses the way the
    /// analysis names it (checked as named, before `..` and links are resolved: a route out of the folders allowed
    /// and back in is refused, as `compare.open` refuses it).
    fn pair_path(&self, p: &Pair) -> Option<PathBuf> {
        let dir = self.shown_dir()?;
        let named = dir.join(&p.file);
        match &self.files {
            crate::folder::Files::Memory(..) => Some(named),
            crate::folder::Files::Disk(guard) => crate::folder::admitted(guard, &named).then(|| crate::project::key(&named)),
        }
    }

    /// The file the analysis's kept pair names, as found from the file shown's folder (`None` without one).
    pub fn kept_pair_path(&self) -> Option<PathBuf> {
        let p = self.doc.as_ref()?.pair.as_ref()?;
        self.pair_path(p)
    }

    /// Whether the comparison open is the one the analysis keeps (`compare.keep`): told when it was compared or kept,
    /// not worked out again (asked every frame).
    pub fn comparison_kept(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.pair.is_some())
            && self.compared().is_some()
            && self.kept_for == Some((self.generation, self.compared_generation))
    }

    /// Whether the file compared is the one `p` names: the same file (however its path is spelled) holding the same
    /// image.
    fn is_pair_file(&self, p: &Pair) -> bool {
        let (Some(side), Some(path)) = (self.compared().and_then(|c| c.doc.as_ref()), self.pair_path(p)) else { return false };
        // By name with `.` and `..` taken away too: where the file system can't tell (a browser's files, a share
        // offline, WASI), a path that climbs still names the file it reaches.
        side.fingerprint == p.fingerprint
            && (side.path == path
                || crate::project::lexical(&side.path) == crate::project::lexical(&path)
                || planck_thermogram::same_file(&side.path, &path))
    }

    /// The pair the analysis keeps as it is now: the comparison open, with its registration and whether the
    /// difference shows, when it is the one kept; else as last kept.
    pub fn kept_pair(&self) -> Option<Pair> {
        let doc = self.doc.as_ref()?;
        let kept = doc.pair.clone()?;
        if !self.comparison_kept() {
            return Some(kept);
        }
        Some(Pair { registration: self.registration().map(|r| r.transform), difference: self.showing_difference(), ..kept })
    }

    /// The kept pair as it is now made the one saved: before the comparison it describes closes or is replaced.
    pub(crate) fn hold_pair(&mut self) {
        let now = self.kept_pair();
        if let Some(doc) = self.doc.as_mut() {
            doc.pair = now;
        }
    }

    /// Tells whether the comparison open is the pair the analysis keeps, and if so takes up its registration and
    /// difference as kept (however it came to be compared: opened with the analysis, or by hand).
    pub(crate) fn take_up_kept_pair(&mut self) {
        self.kept_for = None;
        let Some(p) = self.doc.as_ref().and_then(|d| d.pair.clone()) else { return };
        if self.is_compared || !self.is_pair_file(&p) {
            return;
        }
        self.kept_for = Some((self.generation, self.compared_generation));
        // The same registration as the one held stays as it is (with what a search found).
        if self.registration().map(|r| r.transform) != p.registration {
            self.registered =
                p.registration.map(|t| ((self.generation, self.compared_generation), crate::comparison::Registered { transform: t, found: None }));
        }
        self.show_difference = p.difference.then_some(self.compared_generation);
    }

    /// Keeps the comparison open with the analysis, or keeps none (`compare.keep`).
    pub fn keep_comparison(&mut self, on: bool) -> Result<String, String> {
        if !on {
            self.kept_for = None;
            let doc = self.doc.as_mut().ok_or("no file is open")?;
            return Ok(match doc.pair.take() {
                Some(p) => format!("{} is no longer kept with the analysis", short_name(&p.file)),
                None => "No comparison is kept with the analysis".to_owned(),
            });
        }
        let side = self.compared().and_then(|c| c.doc.as_ref()).ok_or("no file is compared")?;
        let (fingerprint, name) = (side.fingerprint, file_name(&side.path));
        let file = self.pair_name()?;
        let pair = Pair { file, fingerprint, registration: self.registration().map(|r| r.transform), difference: self.showing_difference() };
        let doc = self.doc.as_mut().ok_or("no file is open")?;
        doc.pair = Some(pair);
        self.kept_for = Some((self.generation, self.compared_generation));
        Ok(format!("{name} is kept with the analysis: saved with it, and compared again when it opens"))
    }

    /// Compares the pair the analysis keeps, in place of any comparison open, with its registration and difference:
    /// what to add to the status (empty without one). One that can't be opened, or holds another image than the one
    /// kept, leaves the comparison open as it was.
    pub(crate) fn open_kept_pair(&mut self) -> String {
        self.kept_note = None;
        if self.is_compared {
            return String::new();
        }
        let (said, warn) = self.open_kept_pair_said();
        if warn {
            self.kept_note = said.strip_prefix("; ").map(str::to_owned);
        }
        said
    }

    /// What became of the pair the analysis applied last (as the file opened, or by hand) keeps when it wasn't
    /// compared, or was but its own analysis was refused: `None` otherwise. Told after an analysis applied; one
    /// refused leaves it as it was.
    pub fn kept_pair_note(&self) -> Option<&str> {
        self.kept_note.as_deref()
    }

    /// What to add to the status, and whether it is a warning (not compared, or compared without its own analysis).
    fn open_kept_pair_said(&mut self) -> (String, bool) {
        let Some(p) = self.doc.as_ref().and_then(|d| d.pair.clone()) else { return (String::new(), false) };
        let name = short_name(&p.file);
        if self.is_pair_file(&p) {
            self.take_up_kept_pair();
            // Compared already: its own analysis refused then is said again.
            return match self.compared().map(Session::sidecar_state) {
                Some(crate::analysis::SidecarState::Refused(why)) => {
                    (format!("; compared with {name}, as kept; its own analysis not applied: {why}"), true)
                }
                _ => (format!("; compared with {name}, as kept"), false),
            };
        }
        let Some(path) = self.pair_path(&p) else {
            return (format!("; the file kept to compare, {name}, not opened: {}", crate::folder::refused(Path::new(&p.file))), true);
        };
        // Opened as compare.open does, and checked against the image kept before it is put beside the file shown.
        let (side, opened) = match self.open_side(&path) {
            Ok(s) => s,
            Err(e) => return (format!("; the file kept to compare, {name}, not opened: {e}"), true),
        };
        let Some(side_name) = side.doc.as_ref().filter(|d| d.fingerprint == p.fingerprint).map(|d| file_name(&d.path)) else {
            return (format!("; the file kept to compare, {name}, holds another image than the one kept (changed since?): not compared"), true);
        };
        // What opening it said beyond that it opened (its own analysis applied, or refused) is said too; refused, warned of.
        let refused = matches!(side.sidecar_state(), crate::analysis::SidecarState::Refused(_));
        let rest = opened.strip_prefix(&format!("Opened {side_name}")).unwrap_or("").to_owned();
        match self.install_compared(side, &opened) {
            Ok(_) => (format!("; compared with {name}, as kept{rest}"), refused),
            Err(e) => (format!("; the file kept to compare, {name}, not opened: {e}"), true),
        }
    }

    /// The file shown's measurements laid onto the file compared, through the registration (none: the same fraction
    /// of each image), each with its own local parameters, in their order; empty without a comparison.
    pub fn carried_measurements(&self) -> Vec<Measurement> {
        let (Some(doc), Some(m)) = (self.doc.as_ref(), self.compared_mapping()) else { return Vec::new() };
        doc.measurements.iter().map(|x| Measurement { shape: m.carry(&x.shape), ..x.clone() }).collect()
    }

    /// The file shown's measurements read on the file compared ([`Session::carried_measurements`]), as it reads its
    /// own (its parameters, the measurement's local ones on top); `None` without a comparison. Kept until either
    /// file, its parameters, the measurements or the registration change.
    pub fn compared_readings(&self) -> Option<ComparedReadings> {
        let (doc, side) = (self.doc.as_ref()?, self.compared()?);
        let other = side.doc.as_ref()?;
        let t = self.compared_mapping()?.transform;
        let key: ComparedReadingsKey =
            (self.readings_key(doc), side.readings_key(other), self.compared_generation, [t.dx, t.dy, t.angle_deg, t.scale].map(f32::to_bits));
        if let Some((k, r)) = self.compared_readings.borrow().as_ref()
            && *k == key
        {
            return Some(Arc::clone(r));
        }
        let read: ComparedReadings = side.read_set(&self.carried_measurements()).into_iter().map(|(r, _)| r).collect();
        *self.compared_readings.borrow_mut() = Some((key, Arc::clone(&read)));
        Some(read)
    }
}

/// The change from one reading to the other, kelvin: each statistic of `after` less `before`'s.
pub fn change(before: &Reading, after: &Reading) -> Map<String, Value> {
    let mut o = Map::new();
    for (k, a, b) in
        [("min", before.min, after.min), ("max", before.max, after.max), ("mean", before.mean, after.mean), ("median", before.median, after.median)]
    {
        o.insert(k.to_owned(), num(b - a));
    }
    o
}

/// A kept file's name as a status gives it: its last part.
fn short_name(file: &str) -> String {
    crate::analysis::short(file.rsplit('/').next().unwrap_or(file))
}
