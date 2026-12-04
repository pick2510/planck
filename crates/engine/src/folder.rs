//! The open file's folder: listing it, and the background search for the next or previous thermogram.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use planck_thermogram::{EXTENSIONS, Thermogram};

/// Files checked at most per search, so a folder full of other images ends a search in bounded time.
pub const MAX_CHECKS: usize = 1000;
/// Files that look like thermograms but fail to open, at most per search (each costs a full read).
pub const MAX_FAILED_OPENS: usize = 20;

/// Outcome of a folder search.
pub(crate) enum Found {
    /// A thermogram, already loaded.
    Opened { path: PathBuf, t: Box<Thermogram>, folder: Vec<PathBuf>, skipped: usize },
    /// The search stopped at its limit after `last`; the next search that way continues there.
    Limit { last: PathBuf, folder: Vec<PathBuf>, checked: usize, skipped: usize },
    /// No further thermogram in that direction.
    End { folder: Vec<PathBuf>, skipped: usize },
    /// The folder could not be listed, or the search was cancelled or stopped.
    Failed(String),
}

/// Lists the folder of `current` and looks for the next thermogram in direction `delta`, continuing after `resume`
/// (the last file a limited search checked) if given. Runs off the UI thread.
pub(crate) fn search(current: &Path, resume: Option<&Path>, delta: isize, cancel: &AtomicBool) -> Found {
    let folder = match list(current) {
        Ok(f) => f,
        Err(e) => return Found::Failed(format!("cannot read the folder: {e}")),
    };
    let start = match resume {
        // Files before `at` sort before `last`; `last` itself is at `at` if it still exists.
        Some(last) => {
            let at = folder.partition_point(|p| p.as_path() < last);
            if delta < 0 || folder.get(at).map(PathBuf::as_path) != Some(last) { at } else { at.saturating_add(1) }
        }
        None => match folder.iter().position(|p| p == current) {
            Some(i) if delta < 0 => i,
            Some(i) => i.saturating_add(1),
            None => return Found::End { folder, skipped: 0 },
        },
    };
    let candidates: Vec<PathBuf> = if delta < 0 {
        folder.get(..start).unwrap_or_default().iter().rev().cloned().collect()
    } else {
        folder.get(start..).unwrap_or_default().to_vec()
    };
    let total = candidates.len();
    let mut skipped = 0usize;
    for (i, path) in candidates.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Found::Failed("folder search cancelled".to_owned());
        }
        // Ordinary images (and files gone since listing) are passed over quietly.
        if planck_thermogram::probe(&path) {
            match Thermogram::open(&path) {
                Ok(t) => return Found::Opened { path, t: Box::new(t), folder, skipped },
                Err(_) => skipped += 1,
            }
        }
        let checked = i + 1;
        if (checked == MAX_CHECKS || skipped == MAX_FAILED_OPENS) && checked < total {
            return Found::Limit { last: path, folder, checked, skipped };
        }
    }
    Found::End { folder, skipped }
}

/// Files next to `path` with an extension planck opens, sorted by name, always including `path`. Reads only the
/// directory; whether a file is a thermogram is checked when a search reaches it.
pub fn list(path: &Path) -> std::io::Result<Vec<PathBuf>> {
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str())))
        // Regular files only (following links): reading a pipe or a device would block or never end. Checked after
        // the extension, so other entries cost no lookup.
        .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file()))
        .map(|p| if p.file_name() == path.file_name() { path.to_path_buf() } else { p })
        .collect();
    if !files.iter().any(|p| p == path) {
        files.push(path.to_path_buf());
    }
    files.sort();
    Ok(files)
}

/// [`list`], or just `path` if the folder cannot be read.
pub fn list_or_self(path: &Path) -> Vec<PathBuf> {
    list(path).unwrap_or_else(|_| vec![path.to_path_buf()])
}
