//! Stitching a panorama (`stitch.run`, `docs/stitching.md`): a window picking its frames among the open file's
//! folder (in a browser, the files given together), with the field of view where their files don't hold it and the
//! least overlap. On the desktop the system's dialog then asks where to save it, and it is stitched in the background;
//! in a browser it is stitched at once and downloaded. Either way it opens when done, and the window shows what
//! stitching found.

use std::collections::HashSet;
use std::path::PathBuf;

use eframe::egui;
use planck_thermogram::stitch::{self, Options};
use serde_json::Value;

use planck_engine::thumbs::Thumb;

use super::{App, Download, named};
use crate::theme;

/// Height of a row of the list of files, points: a small picture of each beside its name.
const ROW: f32 = 30.0;

/// The window's choices, kept while it is open.
pub(super) struct StitchWindow {
    /// The frames ticked, among the folder's files (those no longer listed don't count).
    picked: HashSet<PathBuf>,
    /// The field of view is given (for frames whose files don't record it), and what it is, degrees.
    give_fov: bool,
    fov_deg: f32,
    /// The field of view is refined from a full circle the frames close ([`Options::refine_fov`]).
    refine_fov: bool,
    /// The lenses' distortion is estimated from the overlaps ([`Options::estimate_distortion`]).
    estimate_distortion: bool,
    /// The least overlap frames must share, percent of the smaller one.
    overlap_pct: f32,
    /// Why the last Stitch was refused before it began (its frames or where it goes): shown in place of the last
    /// panorama, which is not what was asked for; with how many stitchings had begun then
    /// ([`planck_engine::Session::stitches_begun`]), as one begun since (`stitch.run`) is what the window shows instead.
    refused: Option<(String, u64)>,
    /// "This burst" was asked for, for the file then open (its path and the session's generation, so files given
    /// again under the same names don't count as it), and waits for the times of files not read yet (another file
    /// opened meanwhile drops it: the burst asked for was that file's).
    burst_asked: Option<(PathBuf, u64)>,
    /// The last frame asked for thumbnails not yet made (the list's, or the times a burst needs).
    waiting: bool,
}

impl Default for StitchWindow {
    fn default() -> Self {
        StitchWindow {
            picked: HashSet::new(),
            give_fov: false,
            fov_deg: 30.0,
            refine_fov: false,
            estimate_distortion: false,
            overlap_pct: stitch::DEFAULT_MIN_OVERLAP * 100.0,
            refused: None,
            burst_asked: None,
            waiting: false,
        }
    }
}

impl StitchWindow {
    fn options(&self) -> Options {
        Options {
            fov_deg: self.give_fov.then_some(self.fov_deg),
            min_overlap: self.overlap_pct / 100.0,
            refine_fov: self.refine_fov,
            distortion: None,
            estimate_distortion: self.estimate_distortion,
        }
    }
}

/// Where the panorama goes, from the name the save dialog gave: `.tif` added to a name without an extension, but
/// never over a file of that name, which the dialog didn't ask about (it asked about the name given).
#[cfg(not(target_arch = "wasm32"))]
fn panorama_path(mut chosen: PathBuf) -> Result<PathBuf, String> {
    if chosen.extension().is_some() {
        return Ok(chosen);
    }
    chosen.set_extension("tif");
    if chosen.exists() {
        return Err(format!("{} exists already: pick it in the dialog to replace it, or give another name", chosen.display()));
    }
    Ok(chosen)
}

/// Why the frames picked can't be stitched, if they can't (as the engine would refuse them).
fn frames_reason(count: usize) -> Option<String> {
    if count < 2 {
        Some("Pick two frames or more".to_owned())
    } else if count > stitch::MAX_FRAMES {
        Some(format!("A panorama joins at most {} frames", stitch::MAX_FRAMES))
    } else {
        None
    }
}

impl App {
    /// Opens or closes the panorama window (`ui.stitch`).
    pub(super) fn show_stitch_window(&mut self, on: bool) {
        self.stitch_window = on.then(|| self.stitch_window.take().unwrap_or_default());
    }

    /// The panorama window waits for thumbnails (of the files it lists, or for the times a burst needs).
    pub(super) fn stitch_window_waiting(&self) -> bool {
        self.stitch_window.as_ref().is_some_and(|w| w.waiting)
    }

    /// Whether the panorama window is open.
    pub(super) fn stitch_window_open(&self) -> bool {
        self.stitch_window.is_some()
    }

    /// The panorama window, while it is open.
    pub(super) fn stitch_window(&mut self, ctx: &egui::Context) {
        let Some(mut w) = self.stitch_window.take() else { return };
        let t = theme::tokens(ctx);
        let folder: Vec<PathBuf> = if self.session.doc().is_some() { self.session.folder().to_vec() } else { Vec::new() };
        let open_path = self.session.doc().map(|d| d.path.clone());
        let stitching = self.session.stitching();
        let current = self.session.position().map(|(i, _)| i).filter(|_| !folder.is_empty());
        self.follow_thumbnails_epoch();
        let mut waiting = false;
        // The burst asked for, once the times it needs are read (each asked for here, made in the background).
        if w.burst_asked.is_some() {
            let generation = self.session.generation();
            let same = w.burst_asked.as_ref().is_some_and(|(p, g)| Some(p) == open_path.as_ref() && *g == generation);
            match current.filter(|_| same) {
                Some(at) => {
                    let session = &mut self.session;
                    let found = planck_engine::stitching::burst(folder.len(), at, |i| match session.thumbnail(folder.get(i)?) {
                        None => None,
                        Some(Thumb::Failed(_)) => Some(None),
                        Some(Thumb::Ready { shot, .. }) => Some(Some(shot)),
                    });
                    match found {
                        Ok(run) => {
                            w.picked = folder.get(run).unwrap_or_default().iter().cloned().collect();
                            w.burst_asked = None;
                        }
                        Err(_) => waiting = true,
                    }
                }
                None => w.burst_asked = None,
            }
        }
        // Stitching begun since (another way too, `stitch.run`) is what the window follows now, not a refusal before.
        if w.refused.as_ref().is_some_and(|(_, begun)| *begun != self.session.stitches_begun()) {
            w.refused = None;
        }
        let mut open = true;
        let mut go = false;
        let mut stop = false;
        let frames: Vec<PathBuf> = folder.iter().filter(|p| w.picked.contains(*p)).cloned().collect();
        let reason = frames_reason(frames.len()).or_else(|| self.session.disabled_reason("stitch.run").map(str::to_owned));
        let stop_reason = self.session.disabled_reason("stitch.stop");
        // Below the ribbon, beside the tool pane: not over the button that opened it.
        let at = ctx.content_rect().left_top() + egui::vec2(60.0, 200.0);
        egui::Window::new("Panorama").open(&mut open).collapsible(false).resizable(false).default_width(340.0).default_pos(at).show(ctx, |ui| {
            if folder.is_empty() {
                ui.label("Open one of its frames: the files of its folder are listed here to pick the frames from.");
            } else {
                ui.label(if self.browser {
                    "Frames shot from one standpoint, among the files given:"
                } else {
                    "Frames shot from one standpoint, among the files of the folder:"
                });
                ui.horizontal(|ui| {
                    let r = ui.add_enabled(current.is_some(), egui::Button::new("This burst").small());
                    if named(r, "Pick the burst the open file belongs to")
                        .on_hover_text(format!(
                            "The open file and the files beside it, each shot within {} s of the one before (by the capture times the files record{})",
                            planck_engine::stitching::BURST_GAP_S,
                            if self.browser { "" } else { ", else by when they were written" }
                        ))
                        .clicked()
                    {
                        w.burst_asked = open_path.clone().map(|p| (p, self.session.generation()));
                    }
                    if named(ui.small_button("All"), "Pick every file as a frame").clicked() {
                        w.picked = folder.iter().cloned().collect();
                        w.burst_asked = None;
                    }
                    if named(ui.small_button("None"), "Pick no frame").clicked() {
                        w.picked.clear();
                        w.burst_asked = None;
                    }
                    ui.label(egui::RichText::new(format!("{} of {} picked", frames.len(), folder.len())).color(t.muted));
                });
                if w.burst_asked.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(egui::RichText::new("Reading when the files were shot…").color(t.muted));
                    });
                }
                egui::ScrollArea::vertical().max_height(220.0).auto_shrink([false, true]).show_rows(ui, ROW, folder.len(), |ui, rows| {
                    for p in folder.get(rows).unwrap_or_default() {
                        ui.horizontal(|ui| {
                            let (cell, _) = ui.allocate_exact_size(egui::vec2(ROW * 4.0 / 3.0, ROW - 2.0), egui::Sense::hover());
                            match self.session.thumbnail(p) {
                                Some(Thumb::Ready { width, height, rgba, .. }) => {
                                    let tex = self.thumb_texture(ui.ctx(), p, width, height, &rgba);
                                    #[allow(clippy::cast_precision_loss)] // thumbnail sizes
                                    let size = egui::vec2(width as f32, height as f32);
                                    let shown = egui::Rect::from_center_size(cell.center(), size * (cell.width() / size.x).min(cell.height() / size.y));
                                    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                                    ui.painter().image(tex.id(), shown, uv, egui::Color32::WHITE);
                                }
                                Some(Thumb::Failed(_)) => {
                                    ui.painter().rect_stroke(cell.shrink(1.0), 2.0, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
                                }
                                None => {
                                    ui.painter().rect_filled(cell.shrink(1.0), 2.0, t.field);
                                    waiting = true;
                                }
                            }
                            let mut on = w.picked.contains(p);
                            let mut text = egui::RichText::new(planck_engine::file_name(p));
                            if open_path.as_ref() == Some(p) {
                                text = text.strong();
                            }
                            if ui.checkbox(&mut on, text).changed() {
                                w.burst_asked = None;
                                if on {
                                    w.picked.insert(p.clone());
                                } else {
                                    w.picked.remove(p);
                                }
                            }
                        });
                    }
                });
                ui.label(egui::RichText::new("They are joined best in the order shot, which their names give for most cameras.").color(t.muted));
            }
            ui.add_space(4.0);
            egui::Grid::new("stitch options").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                ui.label("Field of view");
                ui.horizontal(|ui| {
                    named(ui.checkbox(&mut w.give_fov, ""), "Give the field of view")
                        .on_hover_text("For frames whose files don't record it; it then counts for every frame");
                    let r = ui.add_enabled(
                        w.give_fov,
                        egui::DragValue::new(&mut w.fov_deg).range(1.0..=170.0).speed(0.2).max_decimals(2).suffix("° across"),
                    );
                    named(r, "Field of view across, degrees");
                    if !w.give_fov {
                        ui.label(egui::RichText::new("from the files").color(t.muted));
                    }
                });
                ui.end_row();
                ui.label("");
                named(ui.checkbox(&mut w.refine_fov, "Refine it from a full circle"), "Refine the field of view from a full circle")
                    .on_hover_text("For frames shot all the way round: the field of view at which their turns add up to 360°, starting from the one given or the files'");
                ui.end_row();
                let r = ui.label("Least overlap");
                ui.add(egui::DragValue::new(&mut w.overlap_pct).range(2.0..=90.0).speed(0.5).max_decimals(1).suffix(" %"))
                    .labelled_by(r.id)
                    .on_hover_text("How much of the smaller frame two frames must share to be joined; a quarter to a third is safer");
                ui.end_row();
                ui.label("Lens");
                named(ui.checkbox(&mut w.estimate_distortion, "Correct its distortion"), "Estimate and correct the lens distortion")
                    .on_hover_text("The distortion at which the frames' edges agree best where they overlap; takes several times longer");
                ui.end_row();
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let label = if self.browser { "Stitch and download" } else { "Stitch…" };
                let r = ui.add_enabled(reason.is_none(), egui::Button::new(label));
                go = named(r, "Stitch the frames picked into a panorama").on_disabled_hover_text(reason.clone().unwrap_or_default()).clicked();
                let r = ui.add_enabled(stop_reason.is_none(), egui::Button::new("Stop"));
                stop = named(r, "Stop stitching").on_disabled_hover_text(stop_reason.unwrap_or_default()).clicked();
                if stitching {
                    ui.spinner();
                    ui.label("Stitching…");
                }
            });
            if let Some((e, _)) = w.refused.as_ref() {
                ui.separator();
                ui.label(egui::RichText::new(e).color(t.error));
            } else if !stitching {
                self.stitch_outcome(ui, &t);
            }
        });
        self.trim_thumb_textures();
        // Thumbnails asked for this frame are started by the next poll: that frame must come.
        w.waiting = waiting;
        if waiting {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        // Not open any more (its × or `ui.stitch` while it was drawn): its choices go.
        if !open {
            return;
        }
        let opts = w.options();
        self.stitch_window = Some(w);
        if stop {
            self.run("stitch.stop", &Value::Null);
        }
        if go {
            // A refusal is shown until a stitching begins (above): the save dialog cancelled keeps one shown.
            if let Some(e) = self.stitch_frames(&frames, opts) {
                let begun = self.session.stitches_begun();
                if let Some(w) = self.stitch_window.as_mut() {
                    w.refused = Some((e, begun));
                }
            }
        }
    }

    /// What the stitching that ended last found, or why it failed.
    fn stitch_outcome(&self, ui: &mut egui::Ui, t: &theme::Tokens) {
        if let Some(r) = self.session.stitch_report() {
            ui.separator();
            ui.label(egui::RichText::new("Last panorama").strong());
            let round = if r.full_circle { ", all the way round" } else { "" };
            ui.label(format!("{} × {} px, {:.0}° × {:.0}°{round}", r.width, r.height, r.span_deg[0], r.span_deg[1]));
            ui.label(format!("{} of {} frames placed", r.frames.len(), r.frames.len() + r.left_out.len()));
            if !r.left_out.is_empty() {
                let names: Vec<&str> = r.left_out.iter().map(|(_, n)| n.as_str()).collect();
                ui.label(egui::RichText::new(format!("Left out (joined to none of them): {}", names.join(", "))).color(t.warn));
            }
            for note in &r.notes {
                ui.label(egui::RichText::new(note).color(t.muted));
            }
        } else if let Some(e) = self.session.stitch_news().and_then(|n| n.strip_prefix("error: ")) {
            ui.separator();
            ui.label(egui::RichText::new(e).color(t.error));
        }
    }

    /// Stitches the frames picked: on the desktop into the file the system's dialog names, in the background; in a
    /// browser at once, downloaded. Why it was refused before it began, if it was (a failure stitching is the
    /// stitching's news).
    fn stitch_frames(&mut self, frames: &[PathBuf], opts: Options) -> Option<String> {
        if self.browser {
            match self.session.stitch_given(frames, opts) {
                Ok((name, bytes)) => self.downloads.push(Download { name, bytes }),
                Err(e) => self.session.status = format!("error: {e}"),
            }
            self.follow_session();
            None
        } else {
            self.stitch_native(frames, opts)
        }
    }

    /// A browser has no save dialog: it stitches at once ([`App::stitch_frames`]).
    #[cfg(target_arch = "wasm32")]
    #[allow(clippy::unused_self)]
    fn stitch_native(&mut self, _frames: &[PathBuf], _opts: Options) -> Option<String> {
        None
    }

    /// Asks where to save the panorama, then starts stitching into it (with the method `stitch.run` runs, as Open and
    /// Export call theirs for a path chosen in a dialog).
    #[cfg(not(target_arch = "wasm32"))]
    fn stitch_native(&mut self, frames: &[PathBuf], opts: Options) -> Option<String> {
        let first = frames.first()?;
        let stem = first.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let mut dialog =
            rfd::FileDialog::new().add_filter("Panorama (32-bit float °C TIFF)", &["tif", "tiff"]).set_file_name(format!("{stem}-panorama.tif"));
        if let Some(dir) = first.parent() {
            dialog = dialog.set_directory(dir);
        }
        let refused = match panorama_path(dialog.save_file()?).and_then(|out| self.session.stitch(frames, &out, opts)) {
            Ok(m) => {
                self.session.status = m;
                None
            }
            Err(e) => {
                self.session.status = format!("error: {e}");
                Some(e)
            }
        };
        self.follow_session();
        refused
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_picked_are_refused_as_the_engine_refuses_them() {
        assert!(frames_reason(1).is_some());
        assert!(frames_reason(2).is_none());
        assert!(frames_reason(stitch::MAX_FRAMES).is_none());
        assert!(frames_reason(stitch::MAX_FRAMES + 1).is_some());
        let w = StitchWindow::default();
        assert_eq!(w.options().fov_deg, None);
        assert!((w.options().min_overlap - stitch::DEFAULT_MIN_OVERLAP).abs() < 1e-6);
        assert_eq!(w.options().refine_fov, Options::default().refine_fov);
        assert_eq!(w.options().estimate_distortion, Options::default().estimate_distortion);
        assert_eq!(w.options().distortion, Options::default().distortion);
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn tif_added_to_a_name_without_extension_never_goes_over_a_file_not_asked_about() {
        let dir = std::env::temp_dir().join(format!("planck-panorama-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A name with an extension is what the dialog asked about.
        assert_eq!(panorama_path(dir.join("a.tiff")).unwrap(), dir.join("a.tiff"));
        assert_eq!(panorama_path(dir.join("pano")).unwrap(), dir.join("pano.tif"));
        std::fs::write(dir.join("pano.tif"), b"kept").unwrap();
        let e = panorama_path(dir.join("pano")).unwrap_err();
        assert!(e.contains("exists already"), "{e}");
        assert_eq!(std::fs::read(dir.join("pano.tif")).unwrap(), b"kept");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
