//! The open file's folder: listing it, and the background search for the next or previous thermogram.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use planck_thermogram::{EXTENSIONS, Thermogram};

/// Files checked at most per search, so a folder full of other images ends a search in bounded time.
pub const MAX_CHECKS: usize = 1000;
/// Files that look like thermograms but fail to open, at most per search (each costs a full read). Fewer in a
/// browser, where the search holds up the page.
pub const MAX_FAILED_OPENS: usize = if cfg!(all(target_arch = "wasm32", target_os = "unknown")) { 3 } else { 20 };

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

/// Which files on disk a session may read ([`crate::Session::set_read_guard`]): `None` for any, else those the
/// check admits (the MCP server's read root). Browsing, thumbnails and the analysis beside a file all ask it.
pub type ReadGuard = Option<Arc<dyn Fn(&Path) -> bool + Send + Sync>>;

/// Whether `guard` lets `path` be read.
pub(crate) fn admitted(guard: &ReadGuard, path: &Path) -> bool {
    guard.as_ref().is_none_or(|g| g(path))
}

/// Whether two guards are the same one (both none, or one shared check).
pub(crate) fn same_guard(a: &ReadGuard, b: &ReadGuard) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

/// Why a file the guard refuses isn't read.
pub(crate) fn refused(path: &Path) -> String {
    format!("{} is {OUTSIDE}", crate::file_name(path))
}

// The guard refuses alike what is outside, missing or unreadable (telling which could say what exists outside).
const OUTSIDE: &str = "outside the folders this session may read, or not there, or not readable";

/// Where files are browsed: a folder on disk (as far as its guard admits), or files held in memory (picked or
/// dropped together in a browser).
#[derive(Clone)]
pub(crate) enum Files {
    Disk(ReadGuard),
    /// Sorted by name; with the analysis sidecars given among them, by their names.
    Memory(Arc<Vec<(PathBuf, Arc<Vec<u8>>)>>, Arc<crate::analysis::Given>),
}

impl Files {
    fn list(&self, current: &Path) -> std::io::Result<Vec<PathBuf>> {
        match self {
            Files::Disk(guard) => Ok(list(current)?.into_iter().filter(|p| p == current || admitted(guard, p)).collect()),
            Files::Memory(files, _) => Ok(files.iter().map(|(p, _)| p.clone()).collect()),
        }
    }

    /// The bytes of the file given as `path` (found by name in the sorted list).
    fn given(files: &[(PathBuf, Arc<Vec<u8>>)], path: &Path) -> Option<Arc<Vec<u8>>> {
        files.binary_search_by(|(p, _)| p.as_path().cmp(path)).ok().and_then(|i| files.get(i)).map(|(_, data)| Arc::clone(data))
    }

    pub(crate) fn probe(&self, path: &Path) -> bool {
        match self {
            Files::Disk(guard) => admitted(guard, path) && planck_thermogram::probe(path),
            Files::Memory(files, _) => Self::given(files, path).is_some_and(|data| planck_thermogram::probe_bytes(&path.to_string_lossy(), &data)),
        }
    }

    /// A file on disk outside what the guard admits, refused: an access refusal, not a format problem ("cannot read
    /// x.png: outside the folders …").
    pub(crate) fn admit(&self, path: &Path) -> planck_thermogram::Result<()> {
        match self {
            Files::Disk(guard) if !admitted(guard, path) => Err(planck_thermogram::Error::Io {
                path: crate::file_name(path),
                source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, OUTSIDE),
            }),
            _ => Ok(()),
        }
    }

    pub(crate) fn open(&self, path: &Path) -> planck_thermogram::Result<Thermogram> {
        self.admit(path)?;
        match self {
            Files::Disk(_) => Thermogram::open(path),
            Files::Memory(files, _) => match Self::given(files, path) {
                // The limit a file on disk has.
                Some(data) if data.len() as u64 > planck_thermogram::MAX_FILE_LEN => Err(planck_thermogram::Error::TooLarge),
                Some(data) => Thermogram::from_bytes(&data),
                None => Err(planck_thermogram::Error::Unsupported(format!("{} is not among the files given", path.display()))),
            },
        }
    }
}

/// Lists the folder of `current` (or takes `listed`, a project's files in its order) and looks for the next
/// thermogram in direction `delta`, continuing after `resume` (the last file a limited search checked) if given.
/// Runs off the UI thread.
pub(crate) fn search(files: &Files, listed: Option<Vec<PathBuf>>, current: &Path, resume: Option<&Path>, delta: isize, cancel: &AtomicBool) -> Found {
    let sorted = listed.is_none();
    let folder = match listed.map_or_else(|| files.list(current), Ok) {
        Ok(f) => f,
        Err(e) => return Found::Failed(format!("cannot read the folder: {e}")),
    };
    let start = match resume {
        // A list in its own order: `last` is found by place.
        Some(last) if !sorted => match folder.iter().position(|p| p == last) {
            Some(i) if delta < 0 => i,
            Some(i) => i.saturating_add(1),
            None => return Found::End { folder, skipped: 0 },
        },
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
        // Ordinary images (and files gone since listing) are passed over quietly. A project's files were chosen:
        // each is tried (a camera's file under another extension may open though the probe passes it over).
        if !sorted || files.probe(&path) {
            match files.open(&path) {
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
