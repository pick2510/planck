//! The folder strip: a band of thumbnails above the status bar for browsing the open file's folder (in a browser,
//! the files given together). The current file is marked; a click opens another. Thumbnails are made in the
//! background by the engine (`Session::thumbnail`), only for what the strip shows.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Align2, FontId, Rect, Sense, Stroke, TextureHandle, pos2, vec2};
use planck_engine::thumbs::Thumb;
use serde_json::json;

use super::App;
use crate::theme;

/// The strip's height range and first height (points); it can be resized by dragging its top edge.
pub(super) const STRIP_MIN: f32 = 72.0;
const STRIP_DEFAULT: f32 = 120.0;
const STRIP_MAX: f32 = 280.0;
/// The share of the height below the ribbon the strip may take at most, so the picture keeps room.
const STRIP_SHARE: f32 = 0.34;
/// Below this height (under the ribbon) the window shows no strip: the picture needs the room.
const STRIP_ROOM: f32 = 3.0 * STRIP_MIN;
/// Height of a file name under its thumbnail, and the gap between thumbnails.
const LABEL: f32 = 16.0;
const GAP: f32 = 6.0;
/// Pictures kept on the graphics card at most (the engine keeps as many thumbnails).
const MAX_TEXTURES: usize = planck_engine::thumbs::MAX_KEPT;

/// The strip's state between frames.
#[derive(Default)]
pub(super) struct StripState {
    /// Pictures made from the engine's thumbnails, with the frame each was last drawn in.
    textures: HashMap<PathBuf, (TextureHandle, u64)>,
    /// The engine's thumbnail epoch the pictures belong to.
    epoch: u64,
    /// What the strip last scrolled the current file into view for: the file, the thumbnail size and the strip's
    /// width (in whole points). Another file, a resize or a new width brings the current file into view again;
    /// scrolling by hand doesn't change it, so the strip stays where it was scrolled.
    followed: Option<(u64, u32, u32)>,
    /// The last frame asked for thumbnails not yet made.
    waiting: bool,
}

impl App {
    /// The strip holds a picture of the file named `name`.
    pub(super) fn strip_has(&self, name: &str) -> bool {
        self.strip_state.textures.keys().any(|p| p.file_name().is_some_and(|n| n == name))
    }

    /// The strip is shown and waits for thumbnails of files in view.
    pub(super) fn strip_waiting(&self) -> bool {
        self.strip_state.waiting && self.strip_shown() && self.strip_room
    }

    /// The strip is shown: chosen, and a file open with others beside it.
    pub(super) fn strip_shown(&self) -> bool {
        self.strip && self.session.doc().is_some() && self.session.folder().len() > 1
    }

    /// Draws the strip as a bottom panel (call after the status bar, so it sits above it).
    pub(super) fn strip(&mut self, root: &mut egui::Ui) {
        let room = root.available_height();
        self.strip_room = room >= STRIP_ROOM;
        if !self.strip_shown() || !self.strip_room {
            return;
        }
        let t = theme::tokens(root.ctx());
        let max = (room * STRIP_SHARE).clamp(STRIP_MIN, STRIP_MAX);
        egui::Panel::bottom("strip")
            .resizable(true)
            .default_size(STRIP_DEFAULT.min(max))
            .size_range(STRIP_MIN..=max)
            .frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin::symmetric(8, 6)))
            .show(root, |ui| self.strip_contents(ui));
    }

    fn strip_contents(&mut self, ui: &mut egui::Ui) {
        let t = theme::tokens(ui.ctx());
        let ctx = ui.ctx().clone();
        self.follow_thumbnails_epoch();
        let current = self.session.position().map(|(i, _)| i);
        let n = self.session.folder().len();
        // The mouse wheel scrolls along the strip, without Shift; the scroll bar gets room of its own below the names.
        ui.style_mut().always_scroll_the_only_direction = true;
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        let bar = ui.spacing().scroll.allocated_width();
        let height = (ui.available_height() - bar).max(1.0);
        // Room for a 4:3 picture over its name; a file's picture is fitted into it, keeping its shape.
        let pic_h = (height - LABEL).max(8.0);
        let pic_w = (pic_h * 4.0 / 3.0).round();
        let step = pic_w + GAP;
        #[allow(clippy::cast_precision_loss)] // a folder's count
        let total = (step * n as f32 - GAP).max(0.0);
        // The current file is brought into view when it, the thumbnails' size or the strip's width changed.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // sizes in points
        let key = (self.generation, pic_w as u32, ui.available_width().max(0.0) as u32);
        let follow = current.filter(|_| self.strip_state.followed != Some(key));
        let mut open = None;
        let mut compare = None;
        let compared = self.session.compared_path().cloned();
        let mut asked = Vec::new();
        egui::ScrollArea::horizontal().id_salt("strip").auto_shrink([false, false]).show_viewport(ui, |ui, viewport| {
            let (content, _) = ui.allocate_exact_size(vec2(total.max(viewport.width()), height), Sense::hover());
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // non-negative, bounded by n
            let (first, last) =
                (((viewport.min.x / step).floor().max(0.0) as usize).min(n), ((viewport.max.x / step).ceil().max(0.0) as usize).min(n));
            // Only the files in view are copied (a folder may hold tens of thousands).
            let shown: Vec<PathBuf> = self.session.folder().get(first..last).map(<[PathBuf]>::to_vec).unwrap_or_default();
            for (i, path) in (first..).zip(shown.iter()) {
                #[allow(clippy::cast_precision_loss)]
                let x = content.min.x + step * i as f32;
                let cell = Rect::from_min_size(pos2(x, content.min.y), vec2(pic_w, height));
                let pic = Rect::from_min_size(cell.min, vec2(pic_w, pic_h));
                let is_current = current == Some(i);
                let name = planck_engine::file_name(path);
                let response = ui.interact(cell, ui.scope_id().with(("strip", i)), Sense::click());
                response.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::Button, true, is_current, &name));
                let painter = ui.painter_at(cell.expand(GAP / 2.0));
                if response.hovered() && !is_current {
                    painter.rect_filled(cell.expand(1.0), 4.0, t.card);
                }
                let thumb = self.session.thumbnail(path);
                if thumb.is_none() {
                    asked.push(i);
                }
                let mut why = None;
                match thumb {
                    Some(Thumb::Ready { width, height: h, rgba, .. }) => {
                        let tex = self.thumb_texture(&ctx, path, width, h, &rgba);
                        #[allow(clippy::cast_precision_loss)] // thumbnail sizes
                        let size = vec2(width as f32, h as f32);
                        let scale = (pic.width() / size.x).min(pic.height() / size.y);
                        let shown = Rect::from_center_size(pic.center(), size * scale);
                        painter.image(tex.id(), shown, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
                    }
                    Some(Thumb::Failed(e)) => {
                        painter.rect_stroke(pic.shrink(1.0), 3.0, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
                        painter.text(pic.center(), Align2::CENTER_CENTER, "–", FontId::proportional(16.0), t.muted);
                        why = Some(e);
                    }
                    None => {
                        painter.rect_filled(pic.shrink(1.0), 3.0, t.field);
                    }
                }
                if is_current {
                    painter.rect_stroke(pic, 3.0, Stroke::new(2.0, t.accent), egui::StrokeKind::Inside);
                }
                // The file compared with it: outlined thinner, in the text's colour.
                if !is_current && compared.as_ref() == Some(path) {
                    painter.rect_stroke(pic, 3.0, Stroke::new(1.5, t.text), egui::StrokeKind::Inside);
                }
                // The name, cut off to the picture's width.
                let mut job =
                    egui::text::LayoutJob::simple_singleline(name.clone(), FontId::proportional(11.0), if is_current { t.accent } else { t.muted });
                job.wrap = egui::text::TextWrapping::truncate_at_width(pic_w);
                let galley = painter.layout_job(job);
                let at = pos2(cell.center().x - galley.size().x / 2.0, pic.max.y + (LABEL - galley.size().y) / 2.0);
                painter.galley(at, galley, t.muted);
                if follow == Some(i) {
                    ui.scroll_to_rect(cell.expand(GAP), None);
                }
                let tip = match &why {
                    Some(e) => format!("{name}\n{e}"),
                    None => name,
                };
                let response = response.on_hover_text(tip);
                if response.clicked() && !is_current {
                    open = Some(i);
                }
                // Beside the file shown, on the Compare tab.
                if !is_current {
                    response.context_menu(|ui| {
                        if ui.button("Compare with the shown file").clicked() {
                            compare = Some(i);
                        }
                    });
                }
            }
            // Out of view: the current file is scrolled to directly.
            if let Some(i) = follow.filter(|&i| i < first || i >= last) {
                #[allow(clippy::cast_precision_loss)]
                let x = content.min.x + step * i as f32;
                ui.scroll_to_rect(Rect::from_min_size(pos2(x, content.min.y), vec2(pic_w, height)).expand(GAP), None);
            }
        });
        if follow.is_some() {
            self.strip_state.followed = Some(key);
        }
        // The current file's thumbnail is asked for last, so it is made first.
        if let Some(path) = current.filter(|i| asked.contains(i)).and_then(|i| self.session.folder().get(i).cloned()) {
            let _ = self.session.thumbnail(&path);
        }
        // Thumbnails asked for this frame are started by the next poll: that frame must come, even if nothing else
        // moves (the poll before this frame's drawing may have found nothing to do).
        self.strip_state.waiting = !asked.is_empty();
        if !asked.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        self.trim_thumb_textures();
        if let Some(i) = open {
            self.run("file.openAt", &json!({ "index": i }));
        } else if let Some(i) = compare {
            self.run("compare.open", &json!({ "index": i }));
        }
    }

    /// Drops the pictures made from older thumbnails (another palette, other files).
    pub(super) fn follow_thumbnails_epoch(&mut self) {
        let epoch = self.session.thumbnails_epoch();
        if epoch != self.strip_state.epoch {
            self.strip_state.textures.clear();
            self.strip_state.epoch = epoch;
        }
    }

    /// The picture of `path`'s thumbnail (`width × height`, `rgba`), made once and kept while it is drawn, for the
    /// strip and the panorama window alike.
    pub(super) fn thumb_texture(&mut self, ctx: &egui::Context, path: &Path, width: usize, height: usize, rgba: &[u8]) -> TextureHandle {
        let frame = ctx.cumulative_frame_nr();
        if let Some((tex, used)) = self.strip_state.textures.get_mut(path) {
            *used = frame;
            return tex.clone();
        }
        let image = egui::ColorImage::from_rgba_unmultiplied([width, height], rgba);
        let tex = ctx.load_texture(format!("strip:{}", path.display()), image, egui::TextureOptions::LINEAR);
        self.strip_state.textures.insert(path.to_path_buf(), (tex.clone(), frame));
        tex
    }

    /// Pictures not drawn for longest go first when there are too many.
    pub(super) fn trim_thumb_textures(&mut self) {
        if self.strip_state.textures.len() > MAX_TEXTURES {
            let mut by_age: Vec<(u64, PathBuf)> = self.strip_state.textures.iter().map(|(p, (_, used))| (*used, p.clone())).collect();
            by_age.sort();
            let extra = self.strip_state.textures.len() - MAX_TEXTURES;
            for (_, p) in by_age.into_iter().take(extra) {
                self.strip_state.textures.remove(&p);
            }
        }
    }
}
