//! A second thermogram shown beside the open one (the viewer's Compare tab): read as it would open, with its own
//! sidecar's parameters and measurements, and never changed here. While one is open, the automatic temperature range
//! covers both images, so a colour means the same temperature on either side; the palette, the colour steps, the
//! transparency and the isotherm are the shown file's (`docs/compare.md`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use planck_thermogram::compose::{self, Composite, Mode};
use planck_thermogram::plain;
use planck_thermogram::register::{self, Difference, Mapping, Registration, Transform};
use serde::Serialize;

use crate::{PictureKey, ReadBy, Session, View, file_name, folder};

/// How the file compared lies over the file shown: found ([`Session::register_compared`]) or given.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Registered {
    pub transform: Transform,
    /// What the search found, when it was found; `None` when given.
    pub found: Option<Registration>,
}

/// What the difference is worked out from: the files and their temperatures as read, and the registration.
pub(crate) type DifferenceKey = (u64, u64, PictureKey, PictureKey, [u32; 4]);

/// What the Compare tab's pictures are composed from: the files (shown and compared), their temperatures as read,
/// the colours, and each side's surfaces at risk.
/// While the difference shows, the registration it is worked out through, in its place.
pub(crate) type PicturesKey = (u64, u64, PictureKey, PictureKey, View, Vec<f32>, Option<u32>, Option<u32>, Option<[u32; 4]>);

impl Session {
    /// Opens `path` beside the file shown, in place of any compared before (`compare.open`).
    pub fn compare_with(&mut self, path: &Path) -> Result<String, String> {
        let (side, opened) = self.open_side(path)?;
        self.install_compared(side, &opened)
    }

    /// Opens `path` in a session of its own, to be compared (not yet beside the file shown): it, and what opening it
    /// said.
    pub(crate) fn open_side(&self, path: &Path) -> Result<(Session, String), String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        // Files given as bytes (a browser's) are named as given; files on disk absolute, as the folder lists them.
        let path = match self.files {
            folder::Files::Memory(..) => path.to_path_buf(),
            folder::Files::Disk(_) => std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()),
        };
        // (By name too: in a browser the files given have no metadata to tell them apart by.)
        if path == doc.path || planck_thermogram::same_file(&path, &doc.path) {
            return Err(format!("{} is the file shown: pick another to compare it with", file_name(&path)));
        }
        let t = self.files.open(&path).map_err(|e| format!("{}: {e}", file_name(&path)))?;
        let mut side = self.side_session();
        // Named as above (a browser's files as given, so their sidecars are found by those names).
        side.files = self.files.clone();
        let opened = side.install(path.clone(), t, vec![path]);
        Ok((side, opened))
    }

    /// Opens the folder's file at `index` (as the strip counts) beside the file shown (`compare.open` with an
    /// index): in a browser, the files given together.
    pub fn compare_with_at(&mut self, index: usize) -> Result<String, String> {
        let path = self.folder.get(index).cloned().ok_or_else(|| format!("index: the folder holds {} files", self.folder.len()))?;
        self.compare_with(&path)
    }

    /// Opens a thermogram given as bytes (a browser's picker) beside the file shown.
    pub fn compare_with_bytes(&mut self, name: &str, bytes: Vec<u8>) -> Result<String, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let mut side = self.side_session();
        let opened = side.open_files(vec![(name.to_owned(), bytes)])?;
        let Some(other) = side.doc.as_ref() else { return Err(format!("{name}: not a thermogram planck opens")) };
        // The same name and the same image: the file shown again (bytes have no metadata to tell them apart by).
        if other.path.file_name() == doc.path.file_name() && other.fingerprint == doc.fingerprint {
            return Err(format!("{name} is the file shown: pick another to compare it with"));
        }
        self.install_compared(side, &opened)
    }

    /// Closes the file compared (`compare.close`); the range covers the file shown alone again.
    pub fn close_comparison(&mut self) -> Result<String, String> {
        // A pair kept, as it is now, before it closes.
        self.hold_pair();
        let side = self.compared.take().ok_or("no file is compared")?;
        self.compared_pictures = None;
        // Its difference too (only its key made it stale; this frees it).
        self.difference.take();
        self.compared_generation = self.compared_generation.wrapping_add(1);
        if self.view.auto_range {
            self.fit_range();
        }
        Ok(format!("Closed the comparison with {}", side.doc.as_ref().map_or_else(String::new, |d| file_name(&d.path))))
    }

    /// The file compared, opened in a session of its own: its picture, measurements and readings (read only).
    pub fn compared(&self) -> Option<&Session> {
        self.compared.as_deref().filter(|s| s.doc.is_some())
    }

    /// The file compared's path.
    pub fn compared_path(&self) -> Option<&PathBuf> {
        self.compared().and_then(|s| s.doc.as_ref()).map(|d| &d.path)
    }

    /// Counts the files compared (each one opened or closed), so a front end can drop what it drew of the last.
    pub fn compared_generation(&self) -> u64 {
        self.compared_generation
    }

    /// Composes the Compare tab's two pictures, the file shown's and the file compared's, both in the Thermal view
    /// (the photo of the file compared isn't aligned) and with one colour table, the file shown's (its camera
    /// palette, where that is chosen); `true` when they were composed again.
    pub fn update_compared_pictures(&mut self) -> Result<bool, String> {
        let (Some(doc), Some(side)) = (self.doc.as_ref(), self.compared.as_deref()) else {
            self.compared_pictures = None;
            return Ok(false);
        };
        let Some(other) = side.doc.as_ref() else { return Ok(false) };
        let view = self.compared_view();
        let breaks = self.breaks();
        let (risk, other_risk) = (self.shown_risk(), side.shown_risk());
        let difference = self.showing_difference().then(|| {
            let t = self.compared_mapping().map_or_else(Transform::default, |m| m.transform);
            [t.dx, t.dy, t.angle_deg, t.scale].map(f32::to_bits)
        });
        let key: PicturesKey = (
            self.compared_generation,
            self.generation,
            self.picture_key(doc),
            side.picture_key(other),
            view,
            breaks.clone(),
            risk.map(f32::to_bits),
            other_risk.map(f32::to_bits),
            difference,
        );
        if self.compared_pictures.as_ref().is_some_and(|(k, ..)| *k == key) {
            return Ok(false);
        }
        let lut = view.palette.lut_for(&doc.t);
        let opts = |risk| compose::Options {
            mode: Mode::Thermal,
            lut: &lut,
            lo: view.range.0,
            hi: view.range.1,
            breaks: &breaks,
            below: view.below,
            above: view.above,
            isotherm: view.isotherm,
            risk,
            edges: 0.0,
            geometry: None,
            edge_plane: None,
            interpolate: view.interpolate,
        };
        // The temperatures as each side reads them: with local parameters where measurements, the mask or an
        // emissivity image give them.
        let compose_side = |s: &Session, t: &planck_thermogram::Thermogram, risk| {
            let picture = match s.picture() {
                Some(ReadBy::Picture(p)) => Some(p),
                _ => None,
            };
            compose::compose(picture.as_ref().map_or(t, |p| &p.t), &opts(risk)).map_err(|e| e.to_string())
        };
        let left = compose_side(self, &doc.t, risk)?;
        let right = match difference.and_then(|_| self.compared_difference()) {
            // On the file shown's pixels, in colours of its own about no change.
            Some(d) => {
                let span = d.span();
                self.difference_span = Some(span);
                Composite { width: d.width, height: d.height, rgba: d.rgba(span), thermal: None }
            }
            None => compose_side(side, &other.t, other_risk)?,
        };
        self.compared_pictures = Some((key, left, right));
        Ok(true)
    }

    /// The span of the difference's colours, as last composed: `-span..=span` kelvin, blue to red.
    pub fn difference_span(&self) -> Option<f32> {
        self.difference_span.filter(|_| self.showing_difference())
    }

    /// The Compare tab's pictures as last composed ([`Session::update_compared_pictures`]): the file shown's, then
    /// the file compared's.
    pub fn compared_pictures(&self) -> Option<(&Composite, &Composite)> {
        self.compared_pictures.as_ref().filter(|_| self.compared().is_some()).map(|(_, l, r)| (l, r))
    }

    /// The shown file's view as the file compared takes it: its colours and range, in the Thermal view, with nothing
    /// that belongs to the shown file's photo or uncertainties.
    fn compared_view(&self) -> View {
        View {
            mode: Mode::Thermal,
            edges: 0.0,
            shift: (0.0, 0.0),
            uncertainty_map: false,
            // The range is the shown file's: it covers both already.
            auto_range: false,
            climate_range: false,
            ..self.view
        }
    }

    /// How the file compared lies over the file shown, if found or given for this pair (none: the same fraction
    /// of each image across).
    pub fn registration(&self) -> Option<&Registered> {
        self.compared()?;
        self.registered.as_ref().filter(|(k, _)| *k == (self.generation, self.compared_generation)).map(|(_, r)| r)
    }

    /// Places in the file shown to places in the file compared, through the registration (or none).
    pub fn compared_mapping(&self) -> Option<Mapping> {
        let (doc, other) = (self.doc.as_ref()?, self.compared()?.doc.as_ref()?);
        Some(Mapping {
            first: (doc.t.width(), doc.t.height()),
            second: (other.t.width(), other.t.height()),
            transform: self.registration().map_or_else(Transform::default, |r| r.transform),
        })
    }

    /// Searches for how the file compared lies over the file shown (`compare.register`), and takes it when found
    /// (`planck_thermogram::register`); refused, with how well the best agreed, when nothing good enough is.
    pub fn register_compared(&mut self, cancel: &AtomicBool) -> Result<String, String> {
        let side = self.compared().ok_or("no file is compared")?;
        let found = {
            let (a, b) = (self.picture().ok_or("no file is open")?, side.picture().ok_or("no file is compared")?);
            register::register(&a, &b, cancel).map_err(|e| e.to_string())?
        };
        if !found.accepted {
            return Err(format!(
                "no registration found: the images' edges agree at most {:.2} (at least {:.2} wanted) over {:.0} % of the file shown; give one (compare.registration) or compare them as they are",
                found.score,
                register::MIN_SCORE,
                found.overlap * 100.0
            ));
        }
        self.registered = Some(((self.generation, self.compared_generation), Registered { transform: found.transform, found: Some(found) }));
        let t = found.transform;
        Ok(if t.is_identity() {
            format!("No better registration found: the images are compared as they are (agreement {:.2})", found.score)
        } else {
            format!(
                "Registered: moved {:.1}, {:.1} px, turned {:.1}°, scaled {:.3} (agreement {:.2}, {:.2} as they were)",
                t.dx, t.dy, t.angle_deg, t.scale, found.score, found.identity_score
            )
        })
    }

    /// Takes a registration given (`compare.registration`), or none.
    pub fn set_registration(&mut self, transform: Option<Transform>) -> Result<String, String> {
        self.compared().ok_or("no file is compared")?;
        match transform {
            Some(t) => {
                if let Some(problem) = t.problem() {
                    return Err(problem);
                }
                self.registered = Some(((self.generation, self.compared_generation), Registered { transform: t, found: None }));
                Ok(format!("Registration: moved {:.1}, {:.1} px, turned {:.1}°, scaled {:.3}", t.dx, t.dy, t.angle_deg, t.scale))
            }
            None => {
                self.registered = None;
                Ok("No registration: the images are compared as they are".to_owned())
            }
        }
    }

    /// The file compared less the file shown at each pixel of the file shown, kelvin, through the registration
    /// (none: the same fraction across), from the temperatures as each reads them (local parameters included).
    pub fn compared_difference(&self) -> Option<Arc<Difference>> {
        if let Some(d) = self.worked_out_difference() {
            return Some(d);
        }
        let side = self.compared()?;
        let (key, t) = self.difference_key()?;
        let (a, b) = (self.picture()?, side.picture()?);
        let d = Arc::new(register::difference(&a, &b, t));
        *self.difference.borrow_mut() = Some((key, d.clone()));
        Some(d)
    }

    /// [`Session::compared_difference`] when it has been worked out already (shown or saved, and nothing it is
    /// worked out from changed since); `None` otherwise, without working it out.
    pub fn worked_out_difference(&self) -> Option<Arc<Difference>> {
        let (key, _) = self.difference_key()?;
        self.difference.borrow().as_ref().filter(|(k, _)| *k == key).map(|(_, d)| d.clone())
    }

    /// What the difference is worked out from now, and the registration.
    fn difference_key(&self) -> Option<(DifferenceKey, Transform)> {
        let (doc, side) = (self.doc.as_ref()?, self.compared()?);
        let other = side.doc.as_ref()?;
        let t = self.compared_mapping()?.transform;
        let key = (
            self.generation,
            self.compared_generation,
            self.picture_key(doc),
            side.picture_key(other),
            [t.dx, t.dy, t.angle_deg, t.scale].map(f32::to_bits),
        );
        Some((key, t))
    }

    /// The Compare tab shows the difference in place of the file compared (`compare.difference`).
    pub fn show_difference(&mut self, on: bool) -> Result<String, String> {
        self.compared().ok_or("no file is compared")?;
        // For this comparison: another one compared, or this one closed, shows the file compared again.
        self.show_difference = on.then_some(self.compared_generation);
        Ok(if on { "Showing the difference: the file compared less the file shown" } else { "Showing the file compared" }.to_owned())
    }

    /// Whether the Compare tab shows the difference.
    pub fn showing_difference(&self) -> bool {
        self.show_difference == Some(self.compared_generation) && self.compared().is_some()
    }

    /// Saves the difference (`export.difference`): a 32-bit float TIFF marked as planck's temperature difference map
    /// (never read as temperatures), or CSV text, kelvin, at each pixel of the file shown.
    pub fn export_difference(&mut self, path: &Path, separator: Option<plain::CsvSeparator>) -> Result<String, String> {
        self.refuse_input(path)?;
        let csv = match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("tif" | "tiff") if separator.is_none() => None,
            Some("csv") => Some(separator.unwrap_or_default()),
            Some("tif" | "tiff") => return Err("separator: only for CSV (a .csv path)".to_owned()),
            _ => return Err("the difference is saved as .tif, .tiff or .csv".to_owned()),
        };
        let bytes = self.difference_bytes(csv)?;
        crate::analysis::write_replacing(path, &bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(format!("Saved {}", path.display()))
    }

    /// The difference as [`Session::export_difference`] writes it.
    pub fn difference_bytes(&self, csv: Option<plain::CsvSeparator>) -> Result<Vec<u8>, String> {
        let d = self.compared_difference().ok_or("no file is compared")?;
        let t = planck_thermogram::Thermogram::new(d.width, d.height, d.kelvin.clone(), planck_thermogram::SourceFormat::Tiff)
            .map_err(|e| e.to_string())?;
        match csv {
            None => plain::map_tiff_bytes(&t, plain::Map::Difference),
            Some(sep) => plain::csv_bytes(&t, sep),
        }
        .map_err(|e| e.to_string())
    }

    /// A session for the file compared: it reads files as this one does and applies sidecars as this one does.
    fn side_session(&self) -> Session {
        let mut side = Session::new(self.compared_view());
        side.read_guard = self.read_guard.clone();
        side.read_sidecars = self.read_sidecars;
        side.uncertainties = self.uncertainties;
        side.is_compared = true;
        side
    }

    /// Puts `side` beside the file shown; `opened` is what opening it said (its sidecar applied or not, and why),
    /// kept in the result after its first part.
    pub(crate) fn install_compared(&mut self, mut side: Session, opened: &str) -> Result<String, String> {
        let name = side.doc.as_ref().map(|d| file_name(&d.path)).ok_or("nothing to compare")?;
        // Its own sidecar may have set a range of its own: the shown file's governs.
        side.view = self.compared_view();
        side.breaks = self.breaks.clone();
        side.invalidate();
        // Not browsed: its folder is the shown file's.
        side.folder.clear();
        side.files = folder::Files::Disk(self.read_guard.clone());
        side.thumbs.set_files(&side.files, &side.folder);
        // A pair kept, as it is now, before another is compared.
        self.hold_pair();
        self.compared = Some(Box::new(side));
        self.compared_generation = self.compared_generation.wrapping_add(1);
        // The pair kept with the analysis, however it was opened: as kept.
        self.take_up_kept_pair();
        if self.view.auto_range {
            self.fit_range();
        }
        // "Opened NAME" (with "no temperatures …", the sidecar's outcome) said as a comparison.
        let rest = opened.strip_prefix(&format!("Opened {name}")).unwrap_or("");
        Ok(format!("Comparing with {name}{rest}"))
    }
}
