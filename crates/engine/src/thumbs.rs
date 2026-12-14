//! Small pictures of the folder's files for browsing, made in the background: on threads of their own on the
//! desktop, so the window never waits for one, and one per [`Session::poll`] in a browser, which has no threads.
//!
//! Only the files asked for since the last poll are made (those a strip shows), the most recently asked first, and
//! at most [`MAX_KEPT`] are kept; a new palette or another set of files starts afresh.
//!
//! [`Session::poll`]: crate::Session::poll

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

use planck_thermogram::Palette;

use crate::folder::Files;
use crate::stitching::Shot;

/// Largest thumbnail, in pixels (an image is shrunk to fit, keeping its shape).
pub const THUMB_WIDTH: usize = 256;
pub const THUMB_HEIGHT: usize = 192;
/// Thumbnails kept at most (about 200 KB each); those asked for least recently go first.
pub const MAX_KEPT: usize = 160;
/// Thumbnails made at the same time on the desktop.
const WORKERS: usize = 2;

/// A file's thumbnail, or why there is none.
#[derive(Clone, Debug)]
pub enum Thumb {
    /// RGBA pixels, `width × height`; with when the file was shot (to pick a burst of frames).
    Ready { width: usize, height: usize, rgba: Arc<Vec<u8>>, shot: Shot },
    /// The file couldn't be opened, or holds no temperatures.
    Failed(String),
}

/// The thumbnail of `t` as the strip shows it (see [`planck_thermogram::palette::thumbnail`]).
pub fn render(t: &planck_thermogram::Thermogram, palette: Palette) -> Option<(usize, usize, Vec<u8>)> {
    planck_thermogram::palette::thumbnail(t, palette, THUMB_WIDTH, THUMB_HEIGHT)
}

fn make(files: &Files, path: &Path, palette: Palette) -> Thumb {
    match files.open(path) {
        Ok(t) => match render(&t, palette) {
            Some((width, height, rgba)) => {
                Thumb::Ready { width, height, rgba: Arc::new(rgba), shot: Shot::of(&t, path, matches!(files, Files::Disk(_))) }
            }
            None => Thumb::Failed("no temperatures in this file".to_owned()),
        },
        Err(e) => Thumb::Failed(e.to_string()),
    }
}

pub(crate) struct Thumbs {
    palette: Palette,
    files: Option<Files>,
    /// On disk: the folder the thumbnails belong to.
    dir: Option<PathBuf>,
    /// The folder's files: only these get thumbnails.
    listed: std::collections::HashSet<PathBuf>,
    /// Made, with when each was last asked for.
    done: HashMap<PathBuf, (Thumb, u64)>,
    /// Asked for since the last poll, most recent last.
    wanted: Vec<PathBuf>,
    /// Being made for the current start.
    running: Vec<PathBuf>,
    /// Threads making one now, whatever start they belong to: an older start's still count, so a new palette
    /// doesn't add threads while the old ones finish.
    busy: Arc<AtomicUsize>,
    /// Changes when the palette or the files change, so a result for the old ones is dropped.
    epoch: u64,
    clock: u64,
    tx: mpsc::Sender<(u64, PathBuf, Thumb)>,
    rx: mpsc::Receiver<(u64, PathBuf, Thumb)>,
}

impl Thumbs {
    pub(crate) fn new(palette: Palette) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            palette,
            files: None,
            dir: None,
            listed: std::collections::HashSet::new(),
            done: HashMap::new(),
            wanted: Vec::new(),
            running: Vec::new(),
            busy: Arc::new(AtomicUsize::new(0)),
            epoch: 0,
            clock: 0,
            tx,
            rx,
        }
    }

    /// Changes with every new start (palette, files), so a front end can drop the pictures it made from the old ones.
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    fn restart(&mut self) {
        self.done.clear();
        self.wanted.clear();
        self.running.clear();
        self.epoch = self.epoch.wrapping_add(1);
    }

    pub(crate) fn set_palette(&mut self, palette: Palette) {
        if palette != self.palette {
            self.palette = palette;
            self.restart();
        }
    }

    /// The files are now in `files`, listed as `folder`: thumbnails of files no longer listed are dropped; another
    /// place (another folder, other files given in a browser) starts afresh.
    pub(crate) fn set_files(&mut self, files: &Files, folder: &[PathBuf]) {
        let dir = folder.first().and_then(|p| p.parent()).map(Path::to_path_buf);
        self.listed = folder.iter().cloned().collect();
        let same = match (&self.files, files) {
            // The same folder read under the same guard (another guard may admit other files: start afresh).
            (Some(Files::Disk(a)), Files::Disk(b)) => self.dir == dir && crate::folder::same_guard(a, b),
            (Some(Files::Memory(a, _)), Files::Memory(b, _)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        if same {
            // Files no longer listed go; so do those that failed, which are tried again (a file still being copied
            // when it was first asked for).
            let listed = &self.listed;
            self.done.retain(|p, (thumb, _)| listed.contains(p) && matches!(thumb, Thumb::Ready { .. }));
        } else {
            self.files = Some(files.clone());
            self.dir = dir;
            self.restart();
        }
    }

    /// The thumbnail of `path` if made; otherwise it is asked for (made after the next poll). A file not in the
    /// folder gets none.
    pub(crate) fn get(&mut self, path: &Path) -> Option<Thumb> {
        if !self.listed.contains(path) {
            return Some(Thumb::Failed("not in the folder".to_owned()));
        }
        self.clock = self.clock.wrapping_add(1);
        if let Some((thumb, used)) = self.done.get_mut(path) {
            *used = self.clock;
            return Some(thumb.clone());
        }
        if !self.running.iter().any(|p| p == path) {
            self.wanted.retain(|p| p != path);
            self.wanted.push(path.to_path_buf());
        }
        None
    }

    /// Collects finished thumbnails and starts the next ones asked for. Returns whether any is being made.
    pub(crate) fn poll(&mut self) -> bool {
        while let Ok((epoch, path, thumb)) = self.rx.try_recv() {
            if epoch == self.epoch {
                self.running.retain(|p| p != &path);
                self.done.insert(path, (thumb, self.clock));
            }
        }
        // Results of an older start are dropped above; their workers no longer count.
        if self.done.len() > MAX_KEPT {
            let mut by_age: Vec<(u64, PathBuf)> = self.done.iter().map(|(p, (_, used))| (*used, p.clone())).collect();
            by_age.sort();
            for (_, p) in by_age.into_iter().take(self.done.len() - MAX_KEPT) {
                self.done.remove(&p);
            }
        }
        let Some(files) = self.files.clone() else {
            self.wanted.clear();
            return false;
        };
        // What was asked for since the last poll, most recent first; the rest is no longer shown.
        let mut wanted = std::mem::take(&mut self.wanted);
        let mut left = false;
        // A browser makes one per poll, on the page's thread, so the page keeps drawing between them.
        let room = if cfg!(target_arch = "wasm32") { 1 } else { WORKERS.saturating_sub(self.busy.load(Ordering::Relaxed)) };
        left |= wanted.len() > room;
        for path in wanted.drain(..).rev().take(room) {
            self.running.push(path.clone());
            let (tx, files, palette, epoch, busy) = (self.tx.clone(), files.clone(), self.palette, self.epoch, Arc::clone(&self.busy));
            busy.fetch_add(1, Ordering::Relaxed);
            let started = crate::background("thumbnail", move || {
                let thumb = catch_unwind(AssertUnwindSafe(|| make(&files, &path, palette)))
                    .unwrap_or_else(|_| Thumb::Failed("making the thumbnail stopped unexpectedly".to_owned()));
                // Counted off before the result goes, so the poll that collects it may start the next.
                busy.fetch_sub(1, Ordering::Relaxed);
                let _ = tx.send((epoch, path, thumb));
            });
            if started.is_err() {
                // No thread to be had now: asked for again by the next frame that shows it.
                self.busy.fetch_sub(1, Ordering::Relaxed);
                self.running.pop();
                left = true;
            }
        }
        // A browser's job ran right away: collect it now, so it shows with this frame.
        if cfg!(target_arch = "wasm32") {
            while let Ok((epoch, path, thumb)) = self.rx.try_recv() {
                if epoch == self.epoch {
                    self.running.retain(|p| p != &path);
                    self.done.insert(path, (thumb, self.clock));
                }
            }
        }
        // More to make: the caller polls again soon (the strip asks for them again as it draws).
        !self.running.is_empty() || left || self.busy.load(Ordering::Relaxed) > 0
    }
}
