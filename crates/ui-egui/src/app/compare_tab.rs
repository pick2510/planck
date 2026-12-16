//! The Compare tab: the file shown beside another (`compare.open`, View › Compare…, or a thumbnail's menu). Both
//! show the same place: zooming or moving one moves the other, matched by where it lies in each thermal image (a
//! fraction of its width and height), and the pointer over one is marked on the other, with both temperatures there.
//! The colours are the shown file's; the range covers both images while it follows them. The file compared is read
//! only: the file shown's measurements are drawn on it, read there with their change; the file shown is changed on
//! its own tab.

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, TextureHandle, Vec2, pos2, vec2};
use planck_thermogram::compose::{Composite, ThermalMap};
use planck_thermogram::measure::{self, Measurement, Shape};
use planck_thermogram::register::{Mapping, Transform};
use serde_json::json;

use super::{App, ZoomBy};
use crate::theme;

/// Most a picture is enlarged beyond fitting its half, and least (low enough for 1:1 of a small image in a large
/// window).
const MAX_ZOOM: f32 = 64.0;
const MIN_ZOOM: f32 = 0.02;
/// The band over each half naming its file and the temperature under the pointer.
const CAPTION: f32 = 24.0;
/// Between the halves.
const GAP: f32 = 6.0;
/// Around each picture within its half.
const MARGIN: f32 = 8.0;

/// What the Compare tab keeps.
pub(super) struct CompareTab {
    /// The tab is shown (it is there while a file is compared).
    pub open: bool,
    /// How far both pictures are enlarged beyond fitting their halves (1: fitted).
    zoom: f32,
    /// The place at both halves' middles, as a fraction of each thermal image's width and height.
    center: Vec2,
    /// The two pictures, the file shown's and the file compared's (both in the Thermal view).
    textures: Option<[TextureHandle; 2]>,
    /// From the ribbon or the keys while the tab shows (`None` inside: fit).
    pub zoom_by: Option<Option<ZoomBy>>,
    /// [`planck_engine::Session::compared_generation`] last followed.
    generation: u64,
    /// The file shown's picture as last drawn, points per picture pixel (for the status bar).
    pub shown_scale: f32,
    /// A file asked for in a browser's picker, for the file shown then ([`App::compare_picked`]).
    pub requested: bool,
    /// The file shown and the comparison when it was asked for: either changed since, the pick is dropped.
    pub requested_for: Option<(u64, u64)>,
}

impl Default for CompareTab {
    fn default() -> Self {
        Self {
            open: false,
            zoom: 1.0,
            center: vec2(0.5, 0.5),
            textures: None,
            zoom_by: None,
            generation: 0,
            shown_scale: 1.0,
            requested: false,
            requested_for: None,
        }
    }
}

/// One half as drawn: its picture's place on the screen, and how a place in the thermal image maps to it.
#[derive(Clone, Copy)]
struct Side {
    /// Where the picture may show.
    room: Rect,
    /// The whole picture on the screen.
    rect: Rect,
    /// Points per picture pixel.
    scale: f32,
    /// Thermal pixels to picture pixels (none: the picture is the thermal image).
    map: Option<ThermalMap>,
    /// The thermal image's size, pixels.
    thermal: Vec2,
}

impl Side {
    fn place(room: Rect, picture: Vec2, map: Option<ThermalMap>, thermal: Vec2, zoom: f32, center: Vec2) -> Side {
        let fit = (room.width() / picture.x).min(room.height() / picture.y).max(f32::MIN_POSITIVE);
        let scale = fit * zoom;
        let mut side = Side { room, rect: Rect::from_min_size(Pos2::ZERO, picture * scale), scale, map, thermal };
        let middle = side.picture_at(center);
        side.rect = Rect::from_min_size(room.center() - middle * scale, picture * scale);
        side
    }

    /// The picture's pixel at a place given as a fraction of the thermal image.
    fn picture_at(&self, f: Vec2) -> Vec2 {
        let (x, y) = (f.x * self.thermal.x, f.y * self.thermal.y);
        match self.map {
            Some(m) => {
                let (px, py) = m.to_picture(x, y);
                vec2(px, py)
            }
            None => vec2(x, y),
        }
    }

    /// A place in the thermal image (pixels) on the screen.
    fn screen(&self, x: f32, y: f32) -> Pos2 {
        self.rect.min + self.picture_at(vec2(x / self.thermal.x, y / self.thermal.y)) * self.scale
    }

    /// The place under a screen point, as a fraction of the thermal image.
    fn fraction(&self, p: Pos2) -> Vec2 {
        let q = (p - self.rect.min) / self.scale;
        let (x, y) = match self.map {
            Some(m) => ((q.x - m.origin.0) / m.scale, (q.y - m.origin.1) / m.scale),
            None => (q.x, q.y),
        };
        vec2(x / self.thermal.x, y / self.thermal.y)
    }

    /// Points on the screen per whole width and height of the thermal image.
    fn per_fraction(&self) -> Vec2 {
        self.thermal * self.map.map_or(1.0, |m| m.scale) * self.scale
    }

    /// The thermal pixel at a fraction, if it lies within the image.
    fn pixel(&self, f: Vec2) -> Option<(usize, usize)> {
        let (x, y) = (f.x * self.thermal.x, f.y * self.thermal.y);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked within the image
        ((0.0..self.thermal.x).contains(&x) && (0.0..self.thermal.y).contains(&y)).then_some((x as usize, y as usize))
    }
}

/// The zoom `factor` times `zoom`, within the steps' range; one already beyond it (1:1 of a tiny image) only moves
/// back toward it, never jumps.
fn stepped(zoom: f32, factor: f32) -> f32 {
    (zoom * factor).clamp(MIN_ZOOM.min(zoom), MAX_ZOOM.max(zoom))
}

/// A measurement of the file compared as drawn turned with it: its box or ellipse as the outline through its corners
/// or round it (both pass through the registration as points; a box drawn by two corners would stay upright).
fn turned(m: &Measurement) -> Measurement {
    let outline = |points: Vec<(f32, f32)>| Shape::Polygon { points };
    let shape = match m.shape {
        Shape::Area { x, y, w, h } => outline(vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)]),
        Shape::Ellipse { x1, y1, x2, y2 } => {
            let (cx, cy, rx, ry) = ((x1 + x2) / 2.0, (y1 + y2) / 2.0, (x2 - x1) / 2.0, (y2 - y1) / 2.0);
            #[allow(clippy::cast_precision_loss)]
            outline((0..48).map(|i| (i as f32 / 48.0 * std::f32::consts::TAU).sin_cos()).map(|(s, c)| (cx + rx * c, cy + ry * s)).collect())
        }
        ref other => other.clone(),
    };
    Measurement { shape, ..m.clone() }
}

/// A measurement's name on the file compared, with its change there from the file shown: of the statistic its label
/// shows first (a line's maximum, another's mean): "Bx1  Δmean +1.25 K".
fn change_label(m: &Measurement, before: Option<measure::Reading>, after: Option<measure::Reading>, unit: planck_thermogram::Unit) -> String {
    let line = matches!(m.shape, Shape::Line { .. } | Shape::Polyline { .. });
    let (stat, of): (&str, fn(&measure::Reading) -> f32) = if line { ("max", |r| r.max) } else { ("mean", |r| r.mean) };
    match before.zip(after) {
        Some((b, a)) => format!("{}  Δ{stat} {}", m.display_label(), signed(of(&a) - of(&b), unit)),
        None => m.display_label(),
    }
}

/// A temperature difference in the unit's degrees, signed: "+1.25 K".
fn signed(kelvin: f32, unit: planck_thermogram::Unit) -> String {
    format!("{:+.2} {}", unit.span_from_celsius(kelvin), super::span_symbol(unit))
}

/// A picture's size, thermal map and thermal image size.
fn shape(c: &Composite, t: &planck_thermogram::Thermogram) -> (Vec2, Option<ThermalMap>, Vec2) {
    #[allow(clippy::cast_precision_loss)] // image sizes
    (vec2(c.width as f32, c.height as f32), c.thermal, vec2(t.width() as f32, t.height() as f32))
}

impl App {
    /// Whether the Compare tab shows, how far its pictures are enlarged beyond fitting (1: fitted), and the place at
    /// their middles as a fraction of each thermal image (for tests).
    #[doc(hidden)]
    pub fn compare_view(&self) -> (bool, f32, Vec2) {
        (self.compare.open, self.compare.zoom, self.compare.center)
    }

    /// Follows the file compared: one opened shows the tab, fitted; none closes it.
    pub(super) fn follow_comparison(&mut self) {
        let generation = self.session.compared_generation();
        if generation == self.compare.generation {
            return;
        }
        self.compare.generation = generation;
        self.compare.textures = None;
        self.compare.zoom_by = None;
        if self.session.compared().is_some() {
            self.compare.zoom = 1.0;
            self.compare.center = vec2(0.5, 0.5);
            self.show_compare(true);
        } else {
            self.compare.open = false;
        }
    }

    /// Shows the Compare tab (or the thermal image's), the report's hidden.
    pub(super) fn show_compare(&mut self, on: bool) {
        self.compare.open = on && self.session.compared().is_some();
        if self.compare.open {
            self.toggle_report(Some(false));
            self.cancel_drawing();
        }
    }

    /// Composes the tab's two pictures as it shows them, and hands them to the graphics card.
    pub(super) fn ensure_compared_picture(&mut self, ctx: &egui::Context) {
        if self.session.compared().is_none() {
            self.compare.textures = None;
            return;
        }
        if !self.compare.open {
            return;
        }
        let fresh = match self.session.update_compared_pictures() {
            Ok(fresh) => fresh,
            Err(e) => {
                self.session.status = format!("error: {e}");
                return;
            }
        };
        if !fresh && self.compare.textures.is_some() {
            return;
        }
        let Some((left, right)) = self.session.compared_pictures() else { return };
        let side = ctx.input(|i| i.max_texture_side).max(1);
        let images = [super::texture_image(left, side), super::texture_image(right, side)];
        let filter = if self.view().interpolate { egui::TextureOptions::LINEAR } else { egui::TextureOptions::NEAREST };
        match self.compare.textures.as_mut() {
            Some(textures) => {
                for (tex, image) in textures.iter_mut().zip(images) {
                    tex.set(image, filter);
                }
            }
            None => {
                let [l, r] = images;
                self.compare.textures = Some([ctx.load_texture("compare shown", l, filter), ctx.load_texture("compared", r, filter)]);
            }
        }
    }

    /// The menu of View › Compare…: the folder's other files, another file, and closing the comparison.
    pub(super) fn compare_menu(&mut self, ui: &mut egui::Ui) {
        let shown = self.session.doc().map(|d| d.path.clone());
        let compared = self.session.compared_path().cloned();
        let files: Vec<(usize, String, bool)> = self
            .session
            .folder()
            .iter()
            .enumerate()
            .filter(|(_, p)| Some(*p) != shown.as_ref())
            .map(|(i, p)| (i, planck_engine::file_name(p), Some(p) == compared.as_ref()))
            .collect();
        let (mut chosen, mut other, mut close, mut keep) = (None, false, false, None);
        if files.is_empty() {
            ui.label(egui::RichText::new("The folder holds no other thermogram").color(theme::tokens(ui.ctx()).muted));
        } else {
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for (i, name, on) in &files {
                    if ui.selectable_label(*on, name).clicked() {
                        chosen = Some(*i);
                    }
                }
            });
        }
        ui.separator();
        if ui.button("Other file…").clicked() {
            other = true;
        }
        if compared.is_some() {
            // Saved with the analysis, and compared again when the file opens.
            let mut kept = self.session.comparison_kept();
            if ui
                .checkbox(&mut kept, "Keep with the analysis")
                .on_hover_text("Saved with the file shown's analysis, with its registration and difference, and compared again when it opens")
                .changed()
            {
                keep = Some(kept);
            }
            if ui.button("Close the comparison").clicked() {
                close = true;
            }
        }
        // A pair kept that isn't the one open (its file gone, say, or another compared since): forgotten on its own.
        if !self.session.comparison_kept()
            && let Some(p) = self.session.kept_pair()
        {
            let name = p.file.rsplit('/').next().unwrap_or(&p.file).to_owned();
            if ui
                .button(format!("Forget the pair kept ({name})"))
                .on_hover_text("No longer saved with the file shown's analysis, nor compared again when it opens")
                .clicked()
            {
                keep = Some(false);
            }
        }
        if let Some(on) = keep {
            self.run("compare.keep", &json!({ "on": on }));
        } else if let Some(i) = chosen {
            self.run("compare.open", &json!({ "index": i }));
        } else if other {
            self.compare_dialog();
        } else if close {
            self.run("compare.close", &serde_json::Value::Null);
        }
    }

    /// Asks for a thermogram to compare with the file shown: a file dialog, or in a browser the page's picker
    /// ([`App::take_compare_request`], then [`App::compare_picked`]).
    fn compare_dialog(&mut self) {
        if self.browser {
            self.compare.requested = true;
            self.compare.requested_for = Some((self.session.generation(), self.session.compared_generation()));
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let ext = super::thermogram_extensions();
                let ext: Vec<&str> = ext.iter().map(String::as_str).collect();
                let mut dialog = rfd::FileDialog::new().add_filter("Thermogram", &ext);
                if let Some(dir) = self.session.doc().and_then(|d| d.path.parent()) {
                    dialog = dialog.set_directory(dir);
                }
                if let Some(path) = dialog.pick_file() {
                    self.run_on_path("compare.open", &path, json!({}));
                }
            }
        }
    }

    /// In a browser: a file to compare with was asked for since the last call (the page then shows its picker).
    pub fn take_compare_request(&mut self) -> bool {
        std::mem::take(&mut self.compare.requested)
    }

    /// In a browser: compares the thermogram the page's picker read with the file shown.
    pub fn compare_picked(&mut self, name: &str, bytes: Vec<u8>) {
        // Asked for another file shown, or before another comparison was chosen or closed: not for this one.
        if self.compare.requested_for.take() != Some((self.session.generation(), self.session.compared_generation())) {
            self.session.status = format!("error: {name} was picked before another file or comparison was chosen; pick it again");
            return;
        }
        self.session.status = match self.session.compare_with_bytes(name, bytes) {
            Ok(msg) => msg,
            Err(e) => format!("error: {e}"),
        };
        self.follow_session();
    }

    /// The pointer's place marked on a half, if it shows there.
    fn pointer_mark(&self, clip: &egui::Painter, side: &Side, pointed: Option<Vec2>) {
        let Some(f) = pointed else { return };
        let c = side.rect.min + side.picture_at(f) * side.scale;
        if side.room.contains(c) {
            for (stroke, len) in [(Stroke::new(3.0, Color32::from_black_alpha(140)), 9.0), (Stroke::new(1.5, Color32::WHITE), 8.0)] {
                clip.line_segment([c - vec2(len, 0.0), c + vec2(len, 0.0)], stroke);
                clip.line_segment([c - vec2(0.0, len), c + vec2(0.0, len)], stroke);
            }
        }
    }

    /// Under the difference: its colours from colder to warmer, and what it reads over the pixels both measure.
    fn difference_legend(
        &self,
        clip: &egui::Painter,
        room: Rect,
        stats: Option<planck_thermogram::register::DifferenceStats>,
        unit: planck_thermogram::Unit,
        t: &theme::Tokens,
    ) {
        let Some(span) = self.session.difference_span() else { return };
        let bar = Rect::from_min_size(pos2(room.min.x + 8.0, room.max.y - 36.0), vec2((room.width() - 16.0).clamp(40.0, 300.0), 10.0));
        // Room for the line read above the bar, and the labels under it.
        let back = bar.expand2(vec2(8.0, 6.0)).with_min_y(bar.min.y - 20.0).with_max_y(room.max.y - 4.0);
        clip.rect_filled(back, 4.0, t.panel.gamma_multiply(0.92));
        let lut = planck_thermogram::register::difference_lut();
        let mut mesh = egui::Mesh::default();
        for (i, c) in lut.iter().enumerate().step_by(4) {
            #[allow(clippy::cast_precision_loss)]
            let (a, b) = (i as f32 / 256.0, (i + 4) as f32 / 256.0);
            let r = Rect::from_min_max(pos2(bar.min.x + a * bar.width(), bar.min.y), pos2(bar.min.x + b * bar.width(), bar.max.y));
            mesh.add_colored_rect(r, Color32::from_rgb(c[0], c[1], c[2]));
        }
        clip.add(egui::Shape::mesh(mesh));
        let font = FontId::proportional(11.0);
        let y = bar.max.y + 8.0;
        clip.text(pos2(bar.min.x, y), Align2::LEFT_CENTER, signed(-span, unit), font.clone(), t.muted);
        clip.text(pos2(bar.center().x, y), Align2::CENTER_CENTER, "0", font.clone(), t.muted);
        clip.text(pos2(bar.max.x, y), Align2::RIGHT_CENTER, signed(span, unit), font.clone(), t.muted);
        let line = match stats {
            Some(d) => format!("median {}, 90 % within {} … {}", signed(d.median, unit), signed(d.p5, unit), signed(d.p95, unit)),
            None => "the images don't overlap".to_owned(),
        };
        clip.text(pos2(bar.min.x, bar.min.y - 9.0), Align2::LEFT_CENTER, line, font, t.text);
    }

    /// The registration by hand: how the file compared lies over the file shown, found again, or none.
    pub(super) fn registration_menu(&mut self, ui: &mut egui::Ui) {
        let now = self.session.registration().copied();
        let mut r = now.map_or_else(Transform::default, |r| r.transform);
        let before = r;
        let said = match now {
            Some(n) => match n.found {
                Some(f) => format!("Found: edges agree {:.2} ({:.2} as they were)", f.score, f.identity_score),
                None => "Given by hand".to_owned(),
            },
            None => "None: the same place across".to_owned(),
        };
        ui.label(egui::RichText::new(said).color(theme::tokens(ui.ctx()).muted));
        egui::Grid::new("registration").num_columns(2).spacing(vec2(12.0, 4.0)).show(ui, |ui| {
            ui.label("Moved right, px");
            ui.add(egui::DragValue::new(&mut r.dx).speed(0.1).max_decimals(2));
            ui.end_row();
            ui.label("Moved down, px");
            ui.add(egui::DragValue::new(&mut r.dy).speed(0.1).max_decimals(2));
            ui.end_row();
            ui.label("Turned, ° clockwise");
            ui.add(egui::DragValue::new(&mut r.angle_deg).speed(0.05).range(-180.0..=180.0).max_decimals(2));
            ui.end_row();
            ui.label("Scale");
            ui.add(egui::DragValue::new(&mut r.scale).speed(0.001).range(0.1..=10.0).max_decimals(4));
            ui.end_row();
        });
        ui.label(egui::RichText::new("How the object lies in the file compared, in its pixels").color(theme::tokens(ui.ctx()).muted).size(11.0));
        if r != before {
            self.run("compare.registration", &json!({ "dx": r.dx, "dy": r.dy, "angle": r.angle_deg, "scale": r.scale }));
        }
        ui.horizontal(|ui| {
            if ui.button("Find").clicked() {
                self.run("compare.register", &serde_json::Value::Null);
            }
            if ui.add_enabled(now.is_some(), egui::Button::new("None")).clicked() {
                self.run("compare.registration", &json!({}));
            }
        });
    }

    /// The Compare tab: the file shown on the left, the file compared on the right.
    pub(super) fn compare_tab(&mut self, ui: &mut egui::Ui) {
        let t = theme::tokens(ui.ctx());
        let area = ui.max_rect();
        // The panes' resize strips are left to them, as on the thermal image.
        let grab = ui.style().interaction.resize_grab_radius_side;
        let handle = if self.inspector { grab } else { 0.0 };
        let below = if self.strip_shown() && self.strip_room { grab } else { 0.0 };
        let response = ui.allocate_rect(area.with_max_x(area.max.x - handle).with_max_y(area.max.y - below), Sense::click_and_drag());
        let width = ((area.width() - GAP) / 2.0).max(1.0);
        let halves = [area.with_max_x(area.min.x + width), area.with_min_x(area.max.x - width)];
        let rooms = halves.map(|h| h.with_min_y(h.min.y + CAPTION).shrink(MARGIN));
        let (Some(doc), Some(other), Some((lc, rc))) =
            (self.session.doc(), self.session.compared().and_then(|s| s.doc()), self.session.compared_pictures())
        else {
            ui.ctx().request_repaint();
            return;
        };
        let (left, right) = (shape(lc, &doc.t), shape(rc, &other.t));
        let Some([left_tex, right_tex]) = self.compare.textures.as_ref().map(|[l, r]| [l.id(), r.id()]) else {
            ui.ctx().request_repaint();
            return;
        };
        // Registered, or the difference shown: the right half is laid out as the left, the file compared drawn over
        // it through the registration (the difference is on the file shown's pixels already).
        let difference = self.session.showing_difference();
        let mapping: Option<Mapping> = self.session.compared_mapping().filter(|_| difference || self.session.registration().is_some());
        let place = |zoom: f32, center: Vec2| {
            let shown = Side::place(rooms[0], left.0, left.1, left.2, zoom, center);
            let other = match mapping {
                Some(_) => Side::place(rooms[1], left.0, left.1, left.2, zoom, center),
                None => Side::place(rooms[1], right.0, right.1, right.2, zoom, center),
            };
            [shown, other]
        };
        // From the ribbon or the keys: about the middles.
        if let Some(by) = self.compare.zoom_by.take() {
            match by {
                None => (self.compare.zoom, self.compare.center) = (1.0, vec2(0.5, 0.5)),
                Some(ZoomBy::Factor(f)) => self.compare.zoom = stepped(self.compare.zoom, f),
                // The file shown's picture pixel for pixel on the screen.
                Some(ZoomBy::Actual) => {
                    let fitted = place(1.0, self.compare.center)[0].scale;
                    let detail = left.1.map_or(1.0, |m| m.scale.max(1.0));
                    let ppp = ui.ctx().pixels_per_point();
                    // Not held to the steps' range: 1:1 is 1:1 (only kept finite and above nothing).
                    let actual = 1.0 / (fitted * ppp * detail);
                    if actual.is_finite() && actual > 0.0 {
                        self.compare.zoom = actual;
                    }
                }
            }
        }
        // The wheel or a pinch over a picture: about the pointer, both alike.
        let hover = response.hover_pos();
        // The side whose picture's room holds a point.
        let under = |sides: [Side; 2], p: Pos2| sides.into_iter().find(|s| s.room.contains(p));
        if let Some((p, side)) = hover.and_then(|p| under(place(self.compare.zoom, self.compare.center), p).map(|s| (p, s))) {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = (scroll * 0.002).exp() * pinch;
            if (factor - 1.0).abs() > 1e-4 {
                let new = stepped(self.compare.zoom, factor);
                let at = side.fraction(p);
                let per = side.per_fraction() * (new / self.compare.zoom);
                self.compare.center = at - (p - side.room.center()) / per;
                self.compare.zoom = new;
            }
        }
        // A drag (any button) moves both.
        let now = place(self.compare.zoom, self.compare.center);
        if response.dragged()
            && let Some(side) = response.interact_pointer_pos().and_then(|p| under(now, p - response.drag_delta()).or_else(|| under(now, p)))
        {
            self.compare.center -= response.drag_delta() / side.per_fraction();
        }
        self.compare.center = self.compare.center.clamp(Vec2::ZERO, Vec2::splat(1.0));
        let sides = place(self.compare.zoom, self.compare.center);
        self.compare.shown_scale = sides[0].scale * left.1.map_or(1.0, |m| m.scale.max(1.0));
        // Where the pointer is, on both.
        let pointed = hover.and_then(|p| under(sides, p).map(|s| s.fraction(p)));
        let unit = self.view().unit;
        let Some(compared) = self.session.compared() else { return };
        let sessions = [&self.session, compared];
        let painter = ui.painter_at(area);
        painter.line_segment([pos2(area.center().x, area.min.y + 4.0), pos2(area.center().x, area.max.y - 4.0)], Stroke::new(1.0, t.border));
        let diff = if difference { self.session.compared_difference() } else { None };
        let shown_name = planck_engine::file_name(&doc.path);
        for (n, (((side, s), tex), half)) in sides.iter().zip(sessions).zip([left_tex, right_tex]).zip(halves).enumerate() {
            let Some(d) = s.doc() else { continue };
            let clip = ui.painter_at(side.room);
            let band = half.with_max_y(half.min.y + CAPTION);
            // Through the registration: the file compared's places on the file shown's layout.
            let through = mapping.filter(|_| n == 1);
            match (through, diff.as_ref()) {
                // The difference: over the file shown's thermal image.
                (Some(_), Some(dm)) => {
                    #[allow(clippy::cast_precision_loss)]
                    let r = Rect::from_min_max(side.screen(0.0, 0.0), side.screen(dm.width as f32, dm.height as f32));
                    clip.image(tex, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    let reading = pointed.and_then(|f| side.pixel(f)).map(|(x, y)| {
                        let k = dm.kelvin.get(y * dm.width + x).copied().filter(|k| k.is_finite());
                        format!("{} at {x}, {y}", k.map_or_else(|| "–".to_owned(), |k| signed(k, unit)))
                    });
                    let name = format!("{} − {shown_name}", planck_engine::file_name(&d.path));
                    painter.text(band.left_center() + vec2(MARGIN, 0.0), Align2::LEFT_CENTER, &name, FontId::proportional(13.0), t.text);
                    if let Some(r) = reading {
                        painter.text(band.right_center() - vec2(MARGIN, 0.0), Align2::RIGHT_CENTER, r, FontId::proportional(13.0), t.muted);
                    }
                    self.difference_legend(&clip, side.room, dm.stats, unit, &t);
                    self.pointer_mark(&clip, side, pointed);
                    continue;
                }
                // The file compared turned and moved onto the file shown: its picture's corners through the registration.
                (Some(m), _) => {
                    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(u, v): (f32, f32)| {
                        let (px, py) = (u * right.0.x, v * right.0.y);
                        let (tx, ty) = right.1.map_or((px, py), |pm| ((px - pm.origin.0) / pm.scale, (py - pm.origin.1) / pm.scale));
                        let (x, y) = m.inverse(tx, ty);
                        (side.screen(x, y), pos2(u, v))
                    });
                    let mut mesh = egui::Mesh::with_texture(tex);
                    for (p, uv) in corners {
                        mesh.vertices.push(egui::epaint::Vertex { pos: p, uv, color: Color32::WHITE });
                    }
                    mesh.indices.extend([0, 1, 2, 0, 2, 3]);
                    clip.add(egui::Shape::mesh(mesh));
                }
                (None, _) => {
                    clip.image(tex, side.rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
            }
            let to_screen = |x: f32, y: f32| {
                Some(match through {
                    Some(m) => {
                        let (fx, fy) = m.inverse(x, y);
                        side.screen(fx, fy)
                    }
                    None => side.screen(x, y),
                })
            };
            let map = if through.is_some() { right.1 } else { side.map };
            let shown = |x: f32, y: f32| map.is_none_or(|m| m.contains_thermal(x, y));
            if n == 0 {
                let readings = s.readings();
                for (i, m) in d.measurements.iter().enumerate() {
                    let reading = readings.get(i).and_then(|r| r.0);
                    super::draw_measurement(&clip, m, &m.display_label(), reading, unit, &to_screen, &shown, side.room, false);
                }
            } else {
                // The file shown's measurements, laid onto the file compared and read there, each with its change.
                let before = self.session.readings();
                let after = self.session.compared_readings().unwrap_or_else(|| Vec::new().into());
                for (i, m) in self.session.carried_measurements().iter().enumerate() {
                    let reading = after.get(i).copied().flatten();
                    let name = change_label(m, before.get(i).and_then(|r| r.0), reading, unit);
                    let m = if through.is_some() { turned(m) } else { m.clone() };
                    super::draw_measurement(&clip, &m, &name, reading, unit, &to_screen, &shown, side.room, false);
                }
            }
            // The caption: the file, and the temperature under the pointer (here or on the other side).
            let name = planck_engine::file_name(&d.path);
            // The file compared's pixel under the pointer: through the registration, from the file shown's place.
            let pixel = |f: Vec2| match through {
                Some(m) => {
                    let (x, y) = m.forward(f.x * left.2.x, f.y * left.2.y);
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)] // checked within
                    ((0.0..right.2.x).contains(&x) && (0.0..right.2.y).contains(&y)).then_some((x as usize, y as usize))
                }
                None => side.pixel(f),
            };
            // With uncertainties: the temperature ± its uncertainty, as on the thermal image.
            let reading = pointed.and_then(pixel).map(|(x, y)| {
                let c = s.temperature_at(x, y);
                let temperature = unit.format(c);
                let value = match (c.and_then(|_| s.uncertainty_at(x, y)), d.propagation.is_some() && c.is_some()) {
                    (Some(b), _) => format!("{temperature} {}", super::plus_minus(b.combined_k, unit)),
                    (None, true) => format!("{temperature} ± unknown"),
                    (None, false) => temperature,
                };
                format!("{value} at {x}, {y}")
            });
            painter.text(band.left_center() + vec2(MARGIN, 0.0), Align2::LEFT_CENTER, &name, FontId::proportional(13.0), t.text);
            if let Some(r) = reading {
                painter.text(band.right_center() - vec2(MARGIN, 0.0), Align2::RIGHT_CENTER, r, FontId::proportional(13.0), t.muted);
            }
            self.pointer_mark(&clip, side, pointed);
        }
        if hover.is_some() {
            ui.ctx().request_repaint();
        }
    }
}
