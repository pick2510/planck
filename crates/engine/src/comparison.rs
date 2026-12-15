//! A second thermogram shown beside the open one (the viewer's Compare tab): read as it would open, with its own
//! sidecar's parameters and measurements, and never changed here. While one is open, the automatic temperature range
//! covers both images, so a colour means the same temperature on either side; the palette, the colour steps, the
//! transparency and the isotherm are the shown file's (`docs/compare.md`).

use std::path::{Path, PathBuf};

use planck_thermogram::compose::{self, Composite, Mode};

use crate::{PictureKey, ReadBy, Session, View, file_name, folder};

/// What the Compare tab's pictures are composed from: the files (shown and compared), their temperatures as read,
/// the colours, and each side's surfaces at risk.
pub(crate) type PicturesKey = (u64, u64, PictureKey, PictureKey, View, Vec<f32>, Option<u32>, Option<u32>);

impl Session {
    /// Opens `path` beside the file shown, in place of any compared before (`compare.open`).
    pub fn compare_with(&mut self, path: &Path) -> Result<String, String> {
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
        self.install_compared(side, &opened)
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
        let side = self.compared.take().ok_or("no file is compared")?;
        self.compared_pictures = None;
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
        let key: PicturesKey = (
            self.compared_generation,
            self.generation,
            self.picture_key(doc),
            side.picture_key(other),
            view,
            breaks.clone(),
            risk.map(f32::to_bits),
            other_risk.map(f32::to_bits),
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
        let right = compose_side(side, &other.t, other_risk)?;
        self.compared_pictures = Some((key, left, right));
        Ok(true)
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

    /// A session for the file compared: it reads files as this one does and applies sidecars as this one does.
    fn side_session(&self) -> Session {
        let mut side = Session::new(self.compared_view());
        side.read_guard = self.read_guard.clone();
        side.read_sidecars = self.read_sidecars;
        side.uncertainties = self.uncertainties;
        side
    }

    /// Puts `side` beside the file shown; `opened` is what opening it said (its sidecar applied or not, and why),
    /// kept in the result after its first part.
    fn install_compared(&mut self, mut side: Session, opened: &str) -> Result<String, String> {
        let name = side.doc.as_ref().map(|d| file_name(&d.path)).ok_or("nothing to compare")?;
        // Its own sidecar may have set a range of its own: the shown file's governs.
        side.view = self.compared_view();
        side.breaks = self.breaks.clone();
        side.invalidate();
        // Not browsed: its folder is the shown file's.
        side.folder.clear();
        side.files = folder::Files::Disk(self.read_guard.clone());
        side.thumbs.set_files(&side.files, &side.folder);
        self.compared = Some(Box::new(side));
        self.compared_generation = self.compared_generation.wrapping_add(1);
        if self.view.auto_range {
            self.fit_range();
        }
        // "Opened NAME" (with "no temperatures …", the sidecar's outcome) said as a comparison.
        let rest = opened.strip_prefix(&format!("Opened {name}")).unwrap_or("");
        Ok(format!("Comparing with {name}{rest}"))
    }
}
