//! Stitching a panorama from thermograms shot from one standpoint (`docs/stitching.md`): run in the background,
//! written as planck's panorama TIFF (temperatures in °C, with a record of the frames), then opened.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use planck_thermogram::stitch::{self, Frame, Options, Report};
use planck_thermogram::{Thermogram, plain};

use crate::{Session, background, file_name, folder};

/// The longest pause between two frames shot one after the other in one burst, seconds: a sweep round takes a few
/// seconds a frame, another burst begins after a walk to another standpoint.
pub const BURST_GAP_S: i64 = 90;

/// When a file was shot, as far as planck can tell: the capture time its file records, and the time the file was
/// last written (on disk only), both in seconds since 1970 (UTC).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shot {
    pub captured: Option<i64>,
    pub modified: Option<i64>,
}

impl Shot {
    /// The file `t` read from `path`; `on_disk` when it was read from disk (a file given in a browser has no time
    /// of its own).
    pub(crate) fn of(t: &Thermogram, path: &Path, on_disk: bool) -> Shot {
        let modified =
            on_disk.then(|| std::fs::metadata(path).ok()?.modified().ok()).flatten().map(|m| match m.duration_since(std::time::UNIX_EPOCH) {
                Ok(d) => i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
                Err(e) => -i64::try_from(e.duration().as_secs()).unwrap_or(i64::MAX),
            });
        Shot { captured: t.metadata.captured.map(|c| c.timestamp()), modified }
    }
}

/// Whether two frames shot as `a` and `b` belong to one burst: at most [`BURST_GAP_S`] apart by their capture times
/// when both record one, else by when their files were written; never when neither time is known for both (a time
/// of one kind is not compared with one of the other, as a camera's clock and a computer's need not agree).
pub fn same_burst(a: Shot, b: Shot) -> bool {
    let near = |x: i64, y: i64| x.abs_diff(y) <= BURST_GAP_S.unsigned_abs();
    match (a.captured, b.captured, a.modified, b.modified) {
        (Some(x), Some(y), ..) => near(x, y),
        (_, _, Some(x), Some(y)) => near(x, y),
        _ => false,
    }
}

/// The burst file `at` belongs to among the folder's `len` files: the run of files around it, each shot within
/// [`BURST_GAP_S`] of the one before ([`same_burst`]), at most [`stitch::MAX_FRAMES`] in all. `shot(i)` tells when
/// file `i` was shot: `None` while it is not read yet, `Some(None)` for one that is not a thermogram (which ends the
/// run). `Err` with the files to read before it can tell, nearest first; only the files needed are asked for.
pub fn burst(len: usize, at: usize, mut shot: impl FnMut(usize) -> Option<Option<Shot>>) -> Result<std::ops::Range<usize>, Vec<usize>> {
    if at >= len {
        return Ok(at..at);
    }
    let mut wanted = Vec::new();
    let here = match shot(at) {
        None => return Err(vec![at]),
        // Its thumbnail failed: the file alone.
        Some(None) => return Ok(at..at + 1),
        Some(Some(s)) => s,
    };
    let (mut first, mut last) = (at, at);
    let mut prev = here;
    // Earlier files, then later ones, each from the file at the middle; a gap or an unread file stops each way.
    while first > 0 && last - first + 1 < stitch::MAX_FRAMES {
        match shot(first - 1) {
            None => {
                wanted.push(first - 1);
                break;
            }
            Some(Some(s)) if same_burst(s, prev) => {
                first -= 1;
                prev = s;
            }
            Some(_) => break,
        }
    }
    prev = here;
    while last + 1 < len && last - first + 1 < stitch::MAX_FRAMES {
        match shot(last + 1) {
            None => {
                wanted.push(last + 1);
                break;
            }
            Some(Some(s)) if same_burst(prev, s) => {
                last += 1;
                prev = s;
            }
            Some(_) => break,
        }
    }
    if wanted.is_empty() { Ok(first..last + 1) } else { Err(wanted) }
}

/// A panorama being stitched.
pub(crate) struct Job {
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Result<Stitched, String>>,
    output: PathBuf,
    /// The file at the output when stitching started (none if none was): a file that is there instead when the
    /// panorama is done (one of the frames moved there, say) isn't written over.
    output_was: Option<FileState>,
    /// The frames, never written over (checked again before the panorama is written).
    frames: Vec<PathBuf>,
    /// The file opened when stitching started ([`Session::generation`]): the panorama doesn't replace one opened
    /// since (but opens if the file was closed, with none opened after).
    generation: u64,
}

/// What tells a file from another at one path: its identity ([`planck_thermogram::FileId`], which follows a file
/// renamed on Unix only), size and time last written.
#[derive(Debug, PartialEq, Eq)]
struct FileState {
    id: planck_thermogram::FileId,
    len: u64,
    modified: Option<std::time::SystemTime>,
}

fn file_state(path: &Path) -> Option<FileState> {
    let m = std::fs::metadata(path).ok()?;
    Some(FileState { id: planck_thermogram::file_id(path)?, len: m.len(), modified: m.modified().ok() })
}

/// A job dropped (stopped, or its session gone) stops its worker too.
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// A stitched panorama: its TIFF's bytes and what the stitching found.
#[derive(Debug, Clone)]
pub struct Stitched {
    pub tiff: Vec<u8>,
    pub report: Report,
}

/// Stitches frames given by name and read already: the panorama's TIFF and report.
fn stitch_read(frames: &[(String, Thermogram)], opts: &Options, cancel: &AtomicBool) -> Result<Stitched, String> {
    let given: Vec<Frame> = frames.iter().map(|(name, t)| Frame { name, thermogram: t }).collect();
    let pano = stitch::stitch(&given, opts, cancel).map_err(|e| e.to_string())?;
    let sha: Vec<Option<String>> = frames.iter().map(|(_, t)| t.source_sha256()).collect();
    let tiff = plain::panorama_tiff_bytes(&pano.thermogram, &pano.record(&sha)).map_err(|e| e.to_string())?;
    Ok(Stitched { tiff, report: pano.report })
}

/// A frame read, taken in: only its temperatures are kept (not its photo), and the frames' pixels together are
/// bounded as [`stitch::stitch`] bounds them, as each is read (so a batch too large is refused before all of it is
/// held).
fn take_in(mut t: Thermogram, pixels: &mut usize) -> Result<Thermogram, String> {
    t.visible = None;
    *pixels = pixels.saturating_add(t.width().saturating_mul(t.height()));
    if *pixels > stitch::MAX_TOTAL_PIXELS {
        return Err(format!(
            "the frames hold over {:.2} million pixels together, more than one panorama takes: give fewer",
            stitch::MAX_TOTAL_PIXELS as f64 / 1e6
        ));
    }
    Ok(t)
}

/// Refuses too few frames or too many.
fn check_frames(count: usize) -> Result<(), String> {
    if count < 2 {
        return Err("a panorama needs at least two frames".to_owned());
    }
    if count > stitch::MAX_FRAMES {
        return Err(format!("a panorama joins at most {} frames, not {count}", stitch::MAX_FRAMES));
    }
    Ok(())
}

/// What the status says of a panorama stitched and written as `name`.
fn summary(report: &Report, name: &str) -> String {
    format!(
        "Stitched {} of {} frames into {name} ({} × {} px, {:.0}° × {:.0}°{})",
        report.frames.len(),
        report.frames.len() + report.left_out.len(),
        report.width,
        report.height,
        report.span_deg[0],
        report.span_deg[1],
        if report.left_out.is_empty() { String::new() } else { format!("; left out: {}", report.left_out.len()) }
    )
}

/// The name a panorama of frames given (in a browser, where the frames are names) gets: the first frame's, with
/// `-panorama.tif` for its extension, numbered where one of `taken` has it (any case).
fn panorama_name(first: &Path, taken: &[PathBuf]) -> PathBuf {
    let stem = first.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let is_taken = |name: &str| taken.iter().any(|t| t.to_string_lossy().eq_ignore_ascii_case(name));
    let mut name = format!("{stem}-panorama.tif");
    let mut n = 2;
    while is_taken(&name) && n < usize::MAX {
        name = format!("{stem}-panorama ({n}).tif");
        n += 1;
    }
    PathBuf::from(name)
}

impl Session {
    /// Starts stitching the thermograms at `paths`, shot from one standpoint and best given in the order they were
    /// shot, into a panorama written to `output` (a .tif or .tiff, never over a thermogram, a saved analysis or one
    /// of the frames), which then opens (unless the open file has changes not saved, a project is open or another file
    /// is being opened). Runs in the background: [`Session::poll`] finishes it, [`Session::stop_stitch`] stops it.
    pub fn stitch(&mut self, paths: &[PathBuf], output: &Path, opts: Options) -> Result<String, String> {
        if self.stitch.is_some() {
            return Err("a panorama is being stitched already: stop it first".to_owned());
        }
        // One worker at a time: a stopped one still holds its frames until it notices.
        if self.stitch_worker.as_ref().is_some_and(|w| Arc::strong_count(w) > 1) {
            return Err("the stitching stopped is still finishing: try again in a moment".to_owned());
        }
        check_frames(paths.len())?;
        let ext = output.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
        if !matches!(ext.as_deref(), Some("tif" | "tiff")) {
            return Err("a panorama is saved as .tif or .tiff".to_owned());
        }
        self.refuse_input(output)?;
        for (i, p) in paths.iter().enumerate() {
            if planck_thermogram::same_file(p, output) {
                return Err(format!("refusing to write the panorama over one of its frames ({})", p.display()));
            }
            if paths.iter().take(i).any(|q| planck_thermogram::same_file(p, q)) {
                return Err(format!("{} is given twice", p.display()));
            }
        }
        let files = folder::Files::Disk(self.read_guard.clone());
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let frames = paths.to_vec();
        let output_was = file_state(output);
        let paths = paths.to_vec();
        let count = paths.len();
        let worker = Arc::new(());
        let alive = Arc::clone(&worker);
        background("planck-stitch", move || {
            let _alive = alive;
            let work = || -> Result<Stitched, String> {
                let mut frames = Vec::with_capacity(paths.len());
                let mut pixels = 0usize;
                for p in &paths {
                    if flag.load(Ordering::Relaxed) {
                        return Err("stitching stopped".to_owned());
                    }
                    let t = files.open(p).map_err(|e| format!("{}: {e}", p.display()))?;
                    frames.push((file_name(p), take_in(t, &mut pixels)?));
                }
                stitch_read(&frames, &opts, &flag)
            };
            let r = catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err("stitching failed unexpectedly".to_owned()));
            let _ = tx.send(r);
        })
        .map_err(|e| format!("cannot start stitching: {e}"))?;
        self.stitch = Some(Job { cancel, rx, output: output.to_path_buf(), output_was, frames, generation: self.generation() });
        self.stitch_worker = Some(worker);
        self.stitch_report = None;
        // What an earlier stitching said is not what this one says (stopped, it says nothing).
        self.stitch_news = None;
        self.stitches_begun += 1;
        Ok(format!("Stitching {count} frames…"))
    }

    /// Stitches frames given as bytes with their names (a browser's files), at once: the panorama's TIFF and report.
    pub fn stitch_bytes(&self, frames: &[(String, Vec<u8>)], opts: Options) -> Result<Stitched, String> {
        check_frames(frames.len())?;
        let mut read = Vec::with_capacity(frames.len());
        let mut pixels = 0usize;
        for (name, data) in frames {
            let t = Thermogram::from_bytes(data).map_err(|e| format!("{name}: {e}"))?;
            read.push((name.clone(), take_in(t, &mut pixels)?));
        }
        stitch_read(&read, &opts, &AtomicBool::new(false))
    }

    /// In a browser: stitches `paths`, frames among the files given together ([`Session::open_files`]), at once (the
    /// page waits; stitching on disk runs in the background, [`Session::stitch`]). The panorama is added to the
    /// files given, named after the first frame (`NAME-panorama.tif`), and opened in place of the open file unless
    /// that has changes not saved (the status says what was done, as [`Session::stitch`]'s does). Its name and TIFF
    /// (the bytes [`Session::stitch`] writes), for the page to download. As on the desktop, the report of an earlier
    /// panorama goes as this one starts, and a failure is the stitching's news.
    pub fn stitch_given(&mut self, paths: &[PathBuf], opts: Options) -> Result<(String, Vec<u8>), String> {
        let folder::Files::Memory(list, given) = &self.files else {
            return Err("stitching files on disk runs in the background (stitch.run)".to_owned());
        };
        let (list, given) = (Arc::clone(list), Arc::clone(given));
        self.stitch_report = None;
        self.stitch_news = None;
        self.stitches_begun += 1;
        let stitched = self.stitch_listed(&list, paths, opts);
        let Stitched { tiff, report } = match stitched {
            Ok(s) => s,
            Err(e) => {
                self.stitch_news = Some(format!("error: {e}"));
                return Err(e);
            }
        };
        let first = paths.first().map(PathBuf::as_path).unwrap_or(Path::new("frames"));
        let taken: Vec<PathBuf> = list.iter().map(|(p, _)| p.clone()).collect();
        let name = panorama_name(first, &taken);
        let summary = summary(&report, &file_name(&name));
        self.stitch_report = Some(report);
        // Added to the files given whether it opens or not, as on the desktop it is in the folder.
        let mut files: Vec<(PathBuf, Arc<Vec<u8>>)> = list.iter().cloned().collect();
        files.push((name.clone(), Arc::new(tiff.clone())));
        files.sort_by(|a, b| a.0.cmp(&b.0));
        let folder: Vec<PathBuf> = files.iter().map(|(p, _)| p.clone()).collect();
        self.files = folder::Files::Memory(Arc::new(files), given);
        self.status = match self.keeps_open_file() {
            Some(why) => {
                self.list_given(folder);
                format!("{summary}; not opened, as {why}")
            }
            None => match Thermogram::from_bytes(&tiff) {
                Ok(t) => {
                    let msg = self.install(name.clone(), t, folder);
                    let opened = format!("Opened {}", file_name(&name));
                    self.stitch_opened = Some(self.generation());
                    summary + msg.strip_prefix(opened.as_str()).unwrap_or(&msg)
                }
                Err(e) => {
                    self.list_given(folder);
                    format!("error: {summary}, but it doesn't open: {e}")
                }
            },
        };
        self.stitch_news = Some(self.status.clone());
        Ok((file_name(&name), tiff))
    }

    /// The files given, with a panorama added, listed without opening it: a search or a choice waiting to be read
    /// ends (as opening a file ends it), else it would bring back the listing it began with, without the panorama.
    fn list_given(&mut self, folder: Vec<PathBuf>) {
        if let Some(search) = self.search.take() {
            search.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.next_open = None;
        self.folder = folder;
        self.thumbs.set_files(&self.files, &self.folder);
    }

    /// The frames `paths`, each once among `list` (the files given), read and stitched.
    fn stitch_listed(&self, list: &[(PathBuf, Arc<Vec<u8>>)], paths: &[PathBuf], opts: Options) -> Result<Stitched, String> {
        check_frames(paths.len())?;
        let mut frames = Vec::with_capacity(paths.len());
        let mut pixels = 0usize;
        for (i, p) in paths.iter().enumerate() {
            if !list.iter().any(|(q, _)| q == p) {
                return Err(format!("{} is not among the files given", p.display()));
            }
            if paths.iter().take(i).any(|q| q == p) {
                return Err(format!("{} is given twice", p.display()));
            }
            let t = self.files.open(p).map_err(|e| format!("{}: {e}", p.display()))?;
            frames.push((file_name(p), take_in(t, &mut pixels)?));
        }
        stitch_read(&frames, &opts, &AtomicBool::new(false))
    }

    /// Why a panorama done doesn't open in place of the open file, if it doesn't: that would lose work (its changes
    /// not saved, or a project, which opening another file closes).
    fn keeps_open_file(&self) -> Option<&'static str> {
        if self.unsaved() {
            Some("the open file has changes not saved")
        } else if self.project().is_some() {
            Some("a project is open")
        } else {
            None
        }
    }

    /// Whether a panorama is being stitched.
    pub fn stitching(&self) -> bool {
        self.stitch.is_some()
    }

    /// Stops stitching.
    pub fn stop_stitch(&mut self) -> Option<String> {
        // Dropping the job stops its worker.
        self.stitch.take()?;
        Some("Stitching stopped".to_owned())
    }

    /// What the stitching that ended last said (as the status said it then), taken: so a caller can tell it from what
    /// a command of its own said.
    pub fn take_stitch_news(&mut self) -> Option<String> {
        self.stitch_news.take()
    }

    /// What the last panorama stitched here found (none while another is stitched, or after it failed).
    pub fn stitch_report(&self) -> Option<&Report> {
        self.stitch_report.as_ref()
    }

    /// The panorama just written to `path`, opened from the bytes written (not read back: a file put there since is
    /// never taken for it), where the session may read. What opening it said after "Opened NAME": an analysis saved
    /// there applied or refused, a climate from the sensor log, notes on uncertainties; "" for none.
    fn open_written(&mut self, path: &Path, tiff: &[u8]) -> Result<String, planck_thermogram::Error> {
        let files = folder::Files::Disk(self.read_guard.clone());
        files.admit(path)?;
        let t = Thermogram::from_bytes(tiff)?;
        let msg = self.show_read(path, t, files, true);
        let opened = self.doc().map(|d| format!("Opened {}", file_name(&d.path))).unwrap_or_default();
        Ok(msg.strip_prefix(opened.as_str()).unwrap_or(&msg).to_owned())
    }

    /// Which opening ([`Session::generation`]) the last panorama stitched opened as: so a caller waiting for a file it
    /// asked for can tell that one from the panorama.
    pub fn stitch_opened(&self) -> Option<u64> {
        self.stitch_opened
    }

    /// How many stitchings have begun here (started in the background or run at once): so a caller can tell what it
    /// showed of an earlier one from what a later one did.
    pub fn stitches_begun(&self) -> u64 {
        self.stitches_begun
    }

    /// What the stitching that ended last said, not taken.
    pub fn stitch_news(&self) -> Option<&str> {
        self.stitch_news.as_deref()
    }

    /// Finishes stitching that is done: writes the panorama and opens it (unless the open file has changes not
    /// saved, a project is open or another file was opened or is being opened since it started). Over a file that
    /// exists, not while a file is being opened: it waits for that open to end.
    pub(crate) fn poll_stitch(&mut self) {
        let Some(job) = self.stitch.as_ref() else { return };
        // A file being opened (a choice in the folder, Previous or Next) may be the one the panorama would replace:
        // read, but not shown yet, it would then show the old image under the panorama's name. Its open ends
        // first; then the open file is checked as ever (and never written over).
        if self.searching().is_some() && job.output.exists() {
            return;
        }
        let result = match job.rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("stitching ended without a result".to_owned()),
        };
        let Some(job) = self.stitch.take() else { return };
        let done = result.and_then(|s| {
            // Checked again: the destination may have changed while the frames were stitched (one of the frames
            // moved to it, say).
            self.refuse_input(&job.output)?;
            if let Some(p) = job.frames.iter().find(|p| planck_thermogram::same_file(p, &job.output)) {
                return Err(format!("refusing to write the panorama over one of its frames ({})", p.display()));
            }
            // A frame no longer where it was may have been moved over the output, keeping what tells files apart
            // where a file's identity doesn't follow a rename (Windows): not written, to be safe.
            if let Some(p) = job.frames.iter().find(|p| !p.exists()) {
                return Err(format!(
                    "{} is no longer there (moved or deleted while the panorama was stitched): not written, in case it was moved to {}",
                    p.display(),
                    job.output.display()
                ));
            }
            let now = file_state(&job.output);
            if now.is_some() && now != job.output_was {
                return Err(format!(
                    "{} changed while the panorama was stitched (a file was moved or written there): not written over; stitch again to replace it",
                    job.output.display()
                ));
            }
            crate::analysis::write_replacing(&job.output, &s.tiff).map_err(|e| format!("{}: {e}", job.output.display()))?;
            Ok(s)
        });
        match done {
            Ok(Stitched { tiff, report }) => {
                let summary = summary(&report, &file_name(&job.output));
                self.stitch_report = Some(report);
                let keep = self.keeps_open_file().or_else(|| {
                    // A file asked for meanwhile (opened, being opened, or browsed to) is what was asked for last.
                    (self.searching().is_some() || self.next_open.is_some() || (self.generation() != job.generation && self.doc().is_some()))
                        .then_some("another file was opened meanwhile")
                });
                self.status = match keep {
                    Some(why) => format!("{summary}; not opened, as {why}"),
                    None => match self.open_written(&job.output, &tiff) {
                        Ok(note) => {
                            self.stitch_opened = Some(self.generation());
                            summary + &note
                        }
                        Err(e) => format!("error: {summary}, but it doesn't open: {e}"),
                    },
                };
            }
            Err(e) => self.status = format!("error: {e}"),
        }
        self.stitch_news = Some(self.status.clone());
    }
}
