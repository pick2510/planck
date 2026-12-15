//! A second thermogram shown beside the open one (the viewer's Compare tab): read as it would open, with its own
//! sidecar's parameters and measurements, and never changed here. While one is open, the automatic temperature range
//! covers both images, so a colour means the same temperature on either side; the palette, the colour steps, the
//! transparency and the isotherm are the shown file's (`docs/compare.md`).

use std::path::{Path, PathBuf};

use planck_thermogram::compose::Mode;

use crate::{Session, View, file_name, folder};

impl Session {
    /// Opens `path` beside the file shown, in place of any compared before (`compare.open`).
    pub fn compare_with(&mut self, path: &Path) -> Result<String, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        if planck_thermogram::same_file(&path, &doc.path) {
            return Err(format!("{} is the file shown: pick another to compare it with", file_name(&path)));
        }
        let t = self.files.open(&path).map_err(|e| format!("{}: {e}", file_name(&path)))?;
        let mut side = self.side_session();
        side.show_read(&path, t, self.files.clone(), false);
        self.install_compared(side)
    }

    /// Opens the folder's file at `index` (as the strip counts) beside the file shown (`compare.open` with an
    /// index): in a browser, the files given together.
    pub fn compare_with_at(&mut self, index: usize) -> Result<String, String> {
        let path = self.folder.get(index).cloned().ok_or_else(|| format!("index: the folder holds {} files", self.folder.len()))?;
        self.compare_with(&path)
    }

    /// Opens a thermogram given as bytes (a browser's picker) beside the file shown.
    pub fn compare_with_bytes(&mut self, name: &str, bytes: Vec<u8>) -> Result<String, String> {
        self.doc.as_ref().ok_or("no file is open")?;
        let mut side = self.side_session();
        side.open_files(vec![(name.to_owned(), bytes)])?;
        if side.doc.is_none() {
            return Err(format!("{name}: not a thermogram planck opens"));
        }
        self.install_compared(side)
    }

    /// Closes the file compared (`compare.close`); the range covers the file shown alone again.
    pub fn close_comparison(&mut self) -> Result<String, String> {
        let side = self.compared.take().ok_or("no file is compared")?;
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

    /// Composes the file compared's picture with the shown file's colours, in the Thermal view (its photo isn't
    /// aligned); `true` when it was composed again.
    pub fn update_compared_picture(&mut self) -> Result<bool, String> {
        let view = self.compared_view();
        let breaks = self.breaks.clone();
        let Some(side) = self.compared.as_deref_mut() else { return Ok(false) };
        if side.view != view || side.breaks != breaks {
            side.view = view;
            side.breaks = breaks;
            side.invalidate();
        }
        side.update_picture()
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

    fn install_compared(&mut self, mut side: Session) -> Result<String, String> {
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
        let none = self.compared().and_then(Session::picture_stats).is_none();
        Ok(if none { format!("Comparing with {name}: no temperatures in this file") } else { format!("Comparing with {name}") })
    }
}
