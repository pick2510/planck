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

/// A panorama being stitched.
pub(crate) struct Job {
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Result<Stitched, String>>,
    output: PathBuf,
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

impl Session {
    /// Starts stitching the thermograms at `paths`, shot from one standpoint and best given in the order they were
    /// shot, into a panorama written to `output` (a .tif or .tiff, never over a thermogram, a saved analysis or one
    /// of the frames), which then opens (unless the open file has changes not saved or a project is open). Runs in the background: [`Session::poll`] finishes it,
    /// [`Session::stop_stitch`] stops it.
    pub fn stitch(&mut self, paths: &[PathBuf], output: &Path, opts: Options) -> Result<String, String> {
        if self.stitch.is_some() {
            return Err("a panorama is being stitched already: stop it first".to_owned());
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
        let paths = paths.to_vec();
        let count = paths.len();
        background("planck-stitch", move || {
            let work = || -> Result<Stitched, String> {
                let mut frames = Vec::with_capacity(paths.len());
                for p in &paths {
                    if flag.load(Ordering::Relaxed) {
                        return Err("stitching stopped".to_owned());
                    }
                    let t = files.open(p).map_err(|e| format!("{}: {e}", p.display()))?;
                    frames.push((file_name(p), t));
                }
                stitch_read(&frames, &opts, &flag)
            };
            let r = catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err("stitching failed unexpectedly".to_owned()));
            let _ = tx.send(r);
        })
        .map_err(|e| format!("cannot start stitching: {e}"))?;
        self.stitch = Some(Job { cancel, rx, output: output.to_path_buf() });
        self.stitch_report = None;
        Ok(format!("Stitching {count} frames…"))
    }

    /// Stitches frames given as bytes with their names (a browser's files), at once: the panorama's TIFF and report.
    pub fn stitch_bytes(&self, frames: &[(String, Vec<u8>)], opts: Options) -> Result<Stitched, String> {
        check_frames(frames.len())?;
        let read = frames
            .iter()
            .map(|(name, data)| Thermogram::from_bytes(data).map(|t| (name.clone(), t)).map_err(|e| format!("{name}: {e}")))
            .collect::<Result<Vec<_>, _>>()?;
        stitch_read(&read, &opts, &AtomicBool::new(false))
    }

    /// Whether a panorama is being stitched.
    pub fn stitching(&self) -> bool {
        self.stitch.is_some()
    }

    /// Stops stitching.
    pub fn stop_stitch(&mut self) -> Option<String> {
        let job = self.stitch.take()?;
        job.cancel.store(true, Ordering::Relaxed);
        Some("Stitching stopped".to_owned())
    }

    /// What the last panorama stitched here found (none while another is stitched, or after it failed).
    pub fn stitch_report(&self) -> Option<&Report> {
        self.stitch_report.as_ref()
    }

    /// Finishes stitching that is done: writes the panorama and opens it (unless the open file has changes not
    /// saved or a project is open).
    pub(crate) fn poll_stitch(&mut self) {
        let Some(job) = self.stitch.as_ref() else { return };
        let result = match job.rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("stitching ended without a result".to_owned()),
        };
        let Some(job) = self.stitch.take() else { return };
        let done = result.and_then(|s| {
            // Checked again: the destination may have changed while the frames were stitched.
            self.refuse_input(&job.output)?;
            crate::analysis::write_replacing(&job.output, &s.tiff).map_err(|e| format!("{}: {e}", job.output.display()))?;
            Ok(s.report)
        });
        match done {
            Ok(report) => {
                let summary = format!(
                    "Stitched {} of {} frames into {} ({} × {} px, {:.0}° × {:.0}°{})",
                    report.frames.len(),
                    report.frames.len() + report.left_out.len(),
                    file_name(&job.output),
                    report.width,
                    report.height,
                    report.span_deg[0],
                    report.span_deg[1],
                    if report.left_out.is_empty() { String::new() } else { format!("; left out: {}", report.left_out.len()) }
                );
                self.stitch_report = Some(report);
                // Opened in place of the open file, unless that would lose work: its changes not saved, or a
                // project (which opening another file closes).
                let keep = if self.unsaved() {
                    Some("the open file has changes not saved")
                } else if self.project().is_some() {
                    Some("a project is open")
                } else {
                    None
                };
                self.status = match keep {
                    Some(why) => format!("{summary}; not opened, as {why}"),
                    None => match self.open(&job.output, true) {
                        Ok(_) => summary,
                        Err(e) => format!("error: {summary}, but it doesn't open: {e}"),
                    },
                };
            }
            Err(e) => self.status = format!("error: {e}"),
        }
    }
}
