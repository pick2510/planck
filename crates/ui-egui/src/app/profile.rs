//! Lines, polylines and polygons: drawing them on the picture by clicks; and the profile window (the temperature along a line or
//! polyline, plotted against the distance along it).

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};
use planck_thermogram::Unit;
use planck_thermogram::measure::{Sample, Shape};
use serde_json::json;

use super::App;
use crate::theme;

/// What is drawn: a line (two clicks), a polyline (clicks until a double-click or Enter) or a polygon (clicks until
/// the first corner is clicked again, a double-click or Enter).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PathKind {
    Line,
    Polyline,
    Polygon,
}

impl PathKind {
    fn name(self) -> &'static str {
        match self {
            PathKind::Line => "line",
            PathKind::Polyline => "polyline",
            PathKind::Polygon => "polygon",
        }
    }
}

/// A line, polyline or polygon being drawn: the points clicked so far (thermal pixels).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Drawing {
    pub kind: PathKind,
    pub points: Vec<(f32, f32)>,
}

/// The profile window: the measurement it shows, of the file open when it opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ProfileWindow {
    pub index: usize,
    pub generation: u64,
}

/// A picture of the plot asked for: the plot's place on the screen (points) and where the picture goes.
pub(super) struct PlotShot {
    rect: Rect,
    to: ShotTarget,
    /// The window's picture, once the renderer has read it.
    image: std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<egui::ColorImage>>>>,
}

enum ShotTarget {
    #[cfg(not(target_arch = "wasm32"))]
    File(std::path::PathBuf),
    Download(String),
}

/// Points closer than this on the screen are the same click (a double-click's second click adds none).
pub(super) const SAME_POINT: f32 = 4.0;
/// The plot's size in the window at first.
const PLOT_SIZE: Vec2 = vec2(560.0, 280.0);

/// Whether a shape has a profile: lines and polylines.
pub(super) fn is_path(shape: &Shape) -> bool {
    matches!(shape, Shape::Line { .. } | Shape::Polyline { .. })
}

impl App {
    /// Starts drawing a line, polyline or polygon; clicks on the thermal image add its points.
    pub(super) fn start_drawing(&mut self, kind: PathKind) -> String {
        self.drawing = Some(Drawing { kind, points: Vec::new() });
        match kind {
            PathKind::Line => "Click the line's start and end on the image (Esc cancels)".to_owned(),
            PathKind::Polyline => {
                "Click the polyline's points on the image; double-click or Enter ends it (Backspace takes back a point, Esc cancels)".to_owned()
            }
            PathKind::Polygon => "Click the polygon's corners on the image; click the first again, double-click or Enter closes it \
                                  (Backspace takes back a corner, Esc cancels)"
                .to_owned(),
        }
    }

    /// A click while drawing, at thermal point `p`; `same_as_last`: on the last point clicked (adds none);
    /// `on_first`: on the first point. A line ends with its second point, a polygon of three corners or more with a
    /// click on its first.
    pub(super) fn drawing_click(&mut self, p: (f32, f32), same_as_last: bool, on_first: bool) {
        let Some(d) = self.drawing.as_mut() else { return };
        if d.kind == PathKind::Polygon && on_first && !d.points.is_empty() {
            if d.points.len() >= 3 {
                self.finish_drawing();
            } else {
                // A corner on top of the first makes no region.
                self.session.status = format!("A polygon needs three corners or more; {} so far", d.points.len());
            }
            return;
        }
        if d.points.len() >= planck_thermogram::measure::MAX_POINTS {
            self.session.status =
                format!("A {} has at most {} points: double-click or Enter ends it", d.kind.name(), planck_thermogram::measure::MAX_POINTS);
            return;
        }
        if !same_as_last {
            d.points.push(p);
        }
        if d.kind == PathKind::Line && d.points.len() >= 2 {
            self.finish_drawing();
        }
    }

    /// Ends the drawing: adds the line, polyline or polygon (by `measure.add`), selects it and shows a line's or
    /// polyline's profile. Too few points: says so and goes on drawing.
    pub(super) fn finish_drawing(&mut self) {
        let Some(d) = self.drawing.take() else { return };
        let need = match d.kind {
            PathKind::Line => 2,
            PathKind::Polyline | PathKind::Polygon => 3,
        };
        if d.points.len() < need {
            self.session.status = format!("A {} needs {need} points or more; {} so far", d.kind.name(), d.points.len());
            self.drawing = Some(d);
            return;
        }
        let points: Vec<[f32; 2]> = d.points.iter().map(|&(x, y)| [x, y]).collect();
        let shape = if d.kind == PathKind::Polygon { json!({ "polygon": points }) } else { json!(points) };
        if self.run("measure.add", &json!({ "items": [{ "shape": shape }] })) {
            let last = self.session.doc().map_or(0, |d| d.measurements.len().saturating_sub(1));
            self.selected = Some(last);
            self.open_profile(last);
        } else {
            // Refused (the error is in the status bar): the points stay, to take some back or cancel; a line's end
            // is clicked again.
            let mut d = d;
            if d.kind == PathKind::Line {
                d.points.truncate(1);
            }
            self.drawing = Some(d);
        }
    }

    pub(super) fn cancel_drawing(&mut self) {
        if self.drawing.take().is_some() {
            self.session.status = "Drawing cancelled".to_owned();
        }
    }

    /// Takes back the last point clicked.
    pub(super) fn drawing_undo(&mut self) {
        if let Some(d) = self.drawing.as_mut() {
            d.points.pop();
        }
    }

    /// Shows the profile of measurement `i` (when it is a line or polyline).
    pub(super) fn open_profile(&mut self, i: usize) {
        if self.session.doc().and_then(|d| d.measurements.get(i)).is_some_and(|m| is_path(&m.shape)) {
            self.profile = Some(ProfileWindow { index: i, generation: self.session.measurements_generation() });
        }
    }

    /// The measurement the profile window shows, while it is still a line or polyline of the open file.
    pub(super) fn profiled(&self) -> Option<usize> {
        let w = self.profile?;
        let doc = self.session.doc()?;
        (w.generation == self.session.measurements_generation() && doc.measurements.get(w.index).is_some_and(|m| is_path(&m.shape)))
            .then_some(w.index)
    }

    /// The profile window, when open.
    pub(super) fn profile_window(&mut self, ctx: &egui::Context) {
        self.take_plot_shot(ctx);
        let Some(i) = self.profiled() else {
            self.profile = None;
            self.profile_mark = None;
            return;
        };
        let Some(m) = self.session.doc().and_then(|d| d.measurements.get(i)).cloned() else { return };
        let samples = self.session.profile(i).unwrap_or_default();
        let corners = corner_distances(&m.shape);
        let (full_length, complete) =
            m.shape.path().map_or((0.0, true), |p| (planck_thermogram::measure::path_length(&p), planck_thermogram::measure::profile_complete(&p)));
        let unit = self.session.view().unit;
        let name = m.display_label();
        // While a picture of the plot is taken, it is drawn without the pointer's readout and mark.
        let clean = self.plot_shot.is_some();
        let image_mark = self.image_mark.filter(|_| !clean);
        let mut open = true;
        let mut plot_mark = None;
        let mut plot_rect = None;
        let mut save_csv = false;
        let mut save_png = false;
        egui::Window::new(format!("Profile {name}"))
            .id(egui::Id::unique("profile window"))
            .open(&mut open)
            .default_size(PLOT_SIZE + vec2(0.0, 40.0))
            // At first over the bottom left of the picture, clear of the ribbon.
            .pivot(Align2::LEFT_BOTTOM)
            .default_pos(ctx.content_rect().left_bottom() + vec2(16.0, -40.0))
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                let size = vec2(ui.available_width().max(200.0), (ui.available_height() - 34.0).max(140.0));
                let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Image, true, format!("Temperature along {name}")));
                plot_mark = plot(ui, rect, (!clean).then_some(&response), &name, &samples, &corners, (full_length, complete), unit, image_mark);
                plot_rect = Some(rect);
                ui.horizontal(|ui| {
                    save_csv = ui.button("Save CSV…").on_hover_text("The samples: distance, x, y (thermal pixels) and °C").clicked();
                    save_png = ui.button("Save PNG…").on_hover_text("The plot as a picture").clicked();
                });
            });
        self.profile_mark = plot_mark;
        if !open {
            self.profile = None;
            self.profile_mark = None;
        }
        if save_csv {
            self.save_profile_csv(i, &name);
        }
        if save_png && let Some(rect) = plot_rect {
            self.save_profile_png(ctx, rect, &name);
        }
    }

    /// The file's name without extension, and the measurement's, for saved names.
    fn profile_stem(&self, name: &str) -> String {
        let stem = self.session.doc().and_then(|d| d.path.file_stem()).and_then(|s| s.to_str()).unwrap_or("thermogram").to_owned();
        let safe: String = name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
        format!("{stem}-{safe}")
    }

    fn save_profile_csv(&mut self, i: usize, name: &str) {
        let file_name = format!("{}.csv", self.profile_stem(name));
        if self.browser {
            match self.session.profile_csv(i) {
                Ok(bytes) => {
                    self.session.status = format!("Downloading {file_name}");
                    self.downloads.push(super::Download { name: file_name, bytes });
                }
                Err(e) => self.session.status = format!("error: {e}"),
            }
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            self.save_profile_csv_native(i, &file_name);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn save_profile_csv_native(&mut self, i: usize, file_name: &str) {
        let mut d = rfd::FileDialog::new().set_file_name(file_name).add_filter("CSV", &["csv"]);
        if let Some(dir) = self.session.doc().and_then(|d| d.path.parent()) {
            d = d.set_directory(dir);
        }
        if let Some(path) = d.save_file() {
            self.session.status = self.session.export_profile(i, &path).unwrap_or_else(|e| format!("error: {e}"));
        }
    }

    /// Asks for a picture of the window; the plot is cut from it when it comes ([`App::take_plot_shot`]).
    fn save_profile_png(&mut self, ctx: &egui::Context, rect: Rect, name: &str) {
        // Only a whole plot is saved: one partly outside the window is moved in first.
        if !ctx.content_rect().contains_rect(rect) {
            self.session.status = "The plot isn't wholly in the window: move the profile window in to save its picture".to_owned();
            return;
        }
        let file_name = format!("{}-profile.png", self.profile_stem(name));
        let to = if self.browser {
            ShotTarget::Download(file_name)
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let mut d = rfd::FileDialog::new().set_file_name(&file_name).add_filter("PNG image", &["png"]);
                if let Some(dir) = self.session.doc().and_then(|d| d.path.parent()) {
                    d = d.set_directory(dir);
                }
                let Some(path) = d.save_file() else { return };
                // Never over the thermogram being viewed, as the other saves.
                if self.session.doc().is_some_and(|doc| planck_thermogram::same_file(&path, &doc.path)) {
                    self.session.status = "error: refusing to overwrite the open thermogram; choose another name".to_owned();
                    return;
                }
                ShotTarget::File(path)
            }
            #[cfg(target_arch = "wasm32")]
            return;
        };
        let image = std::sync::Arc::new(std::sync::Mutex::new(None));
        let slot = std::sync::Arc::clone(&image);
        let repaint = ctx.clone();
        ctx.request_screenshot(move |picture| {
            if let Ok(mut s) = slot.lock() {
                *s = Some(picture);
            }
            repaint.request_repaint();
        });
        self.plot_shot = Some(PlotShot { rect, to, image });
        self.session.status = "Saving the plot's picture…".to_owned();
    }

    /// The picture of the window asked for by [`App::save_profile_png`], when it has come: the plot cut from it
    /// and saved.
    fn take_plot_shot(&mut self, ctx: &egui::Context) {
        let image = self.plot_shot.as_ref().and_then(|s| s.image.lock().ok().and_then(|mut i| i.take()));
        // Not yet come (the window's picture is of a later frame): the request stays.
        let Some(image) = image else { return };
        let Some(shot) = self.plot_shot.take() else { return };
        let ppp = ctx.pixels_per_point();
        let bytes = crop(&image, shot.rect, ppp).and_then(|(w, h, rgba)| {
            planck_thermogram::palette::encode_rgba(w, h, rgba, planck_thermogram::palette::RenderFormat::Png).map_err(|e| e.to_string())
        });
        self.session.status = match (bytes, shot.to) {
            (Err(e), _) => format!("error: the plot's picture: {e}"),
            (Ok(bytes), ShotTarget::Download(name)) => {
                let status = format!("Downloading {name}");
                self.downloads.push(super::Download { name, bytes });
                status
            }
            // Checked again: another file may have opened since the name was chosen.
            #[cfg(not(target_arch = "wasm32"))]
            (Ok(_), ShotTarget::File(path)) if self.session.doc().is_some_and(|doc| planck_thermogram::same_file(&path, &doc.path)) => {
                "error: refusing to overwrite the open thermogram; choose another name".to_owned()
            }
            #[cfg(not(target_arch = "wasm32"))]
            (Ok(bytes), ShotTarget::File(path)) => match std::fs::write(&path, bytes) {
                Ok(()) => format!("Saved {}", path.display()),
                Err(e) => format!("error: {}: {e}", path.display()),
            },
        };
    }
}

/// The part `rect` (points) of a picture of the window, as RGBA.
fn crop(image: &egui::ColorImage, rect: Rect, ppp: f32) -> Result<(usize, usize, Vec<u8>), String> {
    let [iw, ih] = image.size;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped to the picture
    let clamp = |v: f32, max: usize| (v * ppp).round().clamp(0.0, max as f32) as usize;
    let (x0, y0, x1, y1) = (clamp(rect.min.x, iw), clamp(rect.min.y, ih), clamp(rect.max.x, iw), clamp(rect.max.y, ih));
    if x1 <= x0 || y1 <= y0 {
        return Err("the plot isn't on the screen".to_owned());
    }
    let mut rgba = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
    for y in y0..y1 {
        for x in x0..x1 {
            let c = image.pixels.get(y * iw + x).copied().unwrap_or(Color32::TRANSPARENT);
            rgba.extend_from_slice(&c.to_srgba_unmultiplied());
        }
    }
    Ok((x1 - x0, y1 - y0, rgba))
}

/// Distances along the path where a polyline turns (thermal pixels).
pub(super) fn corner_distances(shape: &Shape) -> Vec<f32> {
    let Shape::Polyline { points } = shape else { return Vec::new() };
    let mut along = 0.0;
    let mut out = Vec::new();
    for pair in points.windows(2) {
        if let [(xa, ya), (xb, yb)] = pair {
            along += (xb - xa).hypot(yb - ya);
            out.push(along);
        }
    }
    out.pop();
    out
}

/// The sample closest to `distance` along the path.
pub(super) fn sample_at(samples: &[Sample], distance: f32) -> Option<&Sample> {
    samples.iter().min_by(|a, b| (a.distance - distance).abs().total_cmp(&(b.distance - distance).abs()))
}

/// A round step for about `count` ticks over `span`: 1, 2 or 5 times a power of ten.
fn nice_step(span: f32, count: f32) -> f32 {
    let raw = (span / count).max(f32::MIN_POSITIVE);
    let power = 10f32.powf(raw.log10().floor());
    let f = raw / power;
    let nice = if f < 1.5 {
        1.0
    } else if f < 3.5 {
        2.0
    } else if f < 7.5 {
        5.0
    } else {
        10.0
    };
    nice * power
}

/// Ticks at multiples of `step` within `lo..=hi`.
fn ticks(lo: f32, hi: f32, step: f32) -> Vec<f32> {
    if !(step > 0.0 && lo.is_finite() && hi.is_finite()) {
        return Vec::new();
    }
    let first = (lo / step).ceil() * step;
    (0..64).map(|k| first + k as f32 * step).take_while(|v| *v <= hi + step * 1e-3).collect()
}

/// A tick's label: as many decimals as the step needs.
fn tick_label(v: f32, step: f32) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a small count of decimals
    let decimals = if step >= 1.0 { 0 } else { (-step.log10()).ceil().clamp(0.0, 4.0) as usize };
    format!("{v:.decimals$}")
}

/// The plot's header (name, statistics `(max, min, mean)` of the sampled part, length) and, when the samples stop
/// short of the path's end (`complete` false, `length` sampled of `full_length`), the warning saying so. Without
/// temperatures, the header says where there are none: along the path, or in its sampled part.
fn summary(name: &str, stats: Option<(f32, f32, f32)>, sym: &str, length: f32, full_length: f32, complete: bool) -> (String, Option<String>) {
    let header = match (stats, complete) {
        (Some((hi, lo, mean)), _) => {
            let shown = if complete { length } else { full_length };
            format!("{name}   max {hi:.1} {sym}   min {lo:.1} {sym}   mean {mean:.1} {sym}   length {shown:.1} px")
        }
        (None, true) => format!("{name}   no temperatures along it"),
        (None, false) => format!("{name}   no temperatures in the sampled part   length {full_length:.1} px"),
    };
    let warning = (!complete).then(|| {
        format!("Only the first {length:.1} px of {full_length:.1} px are sampled ({} samples at most).", planck_thermogram::measure::MAX_SAMPLES)
    });
    (header, warning)
}

/// Draws the plot of `samples` (temperature in `unit` against distance) in `rect`, with the polyline's corners,
/// the profile's name and statistics, and a mark at distance `mark` (from the image). Returns the distance under
/// the pointer, if it is on the plot.
#[allow(clippy::too_many_arguments)] // what one plot shows
fn plot(
    ui: &egui::Ui,
    rect: Rect,
    response: Option<&egui::Response>,
    name: &str,
    samples: &[Sample],
    corners: &[f32],
    (full_length, complete): (f32, bool),
    unit: Unit,
    mark: Option<f32>,
) -> Option<f32> {
    let t = theme::tokens(ui.ctx());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, t.field);
    let small = FontId::proportional(11.0);
    // A file may hold temperatures so large that another unit overflows: those can't be plotted.
    let values: Vec<f32> = samples.iter().filter_map(|s| s.celsius).map(|c| unit.from_celsius(c)).filter(|v| v.is_finite()).collect();
    let length = samples.last().map_or(0.0, |s| s.distance);
    // Name and statistics on the plot, so a saved picture says what it shows.
    let (lo, hi, mean) =
        values.iter().fold((f32::INFINITY, f32::NEG_INFINITY, 0.0f64), |(lo, hi, sum), v| (lo.min(*v), hi.max(*v), sum + f64::from(*v)));
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let mean = (!values.is_empty()).then(|| (mean / values.len() as f64) as f32);
    let sym = unit.symbol();
    let (header, warning) = summary(name, mean.map(|m| (hi, lo, m)), sym, length, full_length, complete);
    // Wrapped to the plot's width, so a long name keeps the statistics in view (and in a saved picture).
    let wrap = (rect.width() - 20.0).max(40.0);
    let header = painter.layout(header, FontId::proportional(12.0), t.text, wrap);
    let mut top = 8.0 + header.size().y;
    painter.galley(rect.left_top() + vec2(10.0, 8.0), header, t.text);
    // Past the most samples taken, only the start is sampled (the statistics are of that part): said on a row of its
    // own, wrapped to the plot's width.
    let warning = warning.map(|text| painter.layout(text, FontId::proportional(11.0), t.warn, wrap));
    if let Some(g) = warning {
        let h = g.size().y;
        painter.galley(rect.left_top() + vec2(10.0, top + 2.0), g, t.warn);
        top += h + 2.0;
    }
    let plot = Rect::from_min_max(rect.min + vec2(54.0, top + 22.0), rect.max - vec2(14.0, 38.0));
    if mean.is_none() || !(hi - lo).is_finite() || plot.width() < 20.0 || plot.height() < 20.0 {
        return None;
    }
    // Some room above and below the curve; a flat one gets a degree either side.
    let (mut y0, mut y1) = (lo, hi);
    if y1 - y0 < 1e-3 {
        y0 -= 0.5;
        y1 += 0.5;
    }
    let pad = (y1 - y0) * 0.06;
    let (y0, y1) = (y0 - pad, y1 + pad);
    let x1 = length.max(1.0);
    let to_screen = |d: f32, v: f32| pos2(plot.left() + d / x1 * plot.width(), plot.bottom() - (v - y0) / (y1 - y0) * plot.height());
    // Grid, ticks and labels.
    let grid = Stroke::new(1.0, t.border);
    let ystep = nice_step(y1 - y0, 5.0);
    for v in ticks(y0, y1, ystep) {
        let y = to_screen(0.0, v).y;
        painter.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], grid);
        painter.text(pos2(plot.left() - 6.0, y), Align2::RIGHT_CENTER, tick_label(v, ystep), small.clone(), t.muted);
    }
    let xstep = nice_step(x1, (plot.width() / 80.0).max(2.0));
    // Only ticks on the plot (a step's rounding can put the last just past its end).
    for d in ticks(0.0, x1, xstep).into_iter().filter(|d| *d <= x1) {
        let x = to_screen(d, y0).x;
        painter.line_segment([pos2(x, plot.top()), pos2(x, plot.bottom())], grid);
        painter.text(pos2(x, plot.bottom() + 4.0), Align2::CENTER_TOP, tick_label(d, xstep), small.clone(), t.muted);
    }
    painter.text(pos2(plot.left() - 6.0, plot.top() - 4.0), Align2::RIGHT_BOTTOM, sym, small.clone(), t.muted);
    painter.text(pos2(plot.right(), rect.bottom() - 4.0), Align2::RIGHT_BOTTOM, "distance along it, thermal pixels", small.clone(), t.muted);
    // The polyline's corners, while they are far enough apart to tell (a dense polyline would hide the curve).
    let spaced = corners.len() < 2
        || plot.width() / x1 * corners.windows(2).map(|w| if let [a, b] = w { b - a } else { 0.0 }).fold(f32::INFINITY, f32::min) >= 6.0;
    for &d in corners.iter().filter(|_| spaced) {
        let x = to_screen(d, y0).x;
        painter.add(egui::Shape::dashed_line(&[pos2(x, plot.top()), pos2(x, plot.bottom())], Stroke::new(1.0, t.muted), 3.0, 3.0));
    }
    painter.rect_stroke(plot, 0.0, Stroke::new(1.0, t.border), egui::StrokeKind::Middle);
    // The curve, broken where there is no temperature.
    let mut run: Vec<Pos2> = Vec::new();
    let curve = Stroke::new(1.8, t.accent);
    let flush = |run: &mut Vec<Pos2>| {
        match run.len() {
            0 => {}
            1 => {
                if let Some(p) = run.first() {
                    painter.circle_filled(*p, 1.5, t.accent);
                }
            }
            _ => {
                painter.add(egui::Shape::line(std::mem::take(run), curve));
            }
        }
        run.clear();
    };
    for s in samples {
        match s.celsius {
            Some(c) if unit.from_celsius(c).is_finite() => run.push(to_screen(s.distance, unit.from_celsius(c))),
            Some(_) => flush(&mut run),
            None => flush(&mut run),
        }
    }
    flush(&mut run);
    // The pointer's distance, or the one marked on the image.
    let hovered = response
        .and_then(egui::Response::hover_pos)
        .filter(|p| plot.expand2(vec2(0.0, 20.0)).contains(*p))
        .map(|p| ((p.x - plot.left()) / plot.width() * x1).clamp(0.0, length));
    if let Some(s) = hovered.or(mark).and_then(|d| sample_at(samples, d)) {
        let x = to_screen(s.distance, y0).x;
        painter.line_segment([pos2(x, plot.top()), pos2(x, plot.bottom())], Stroke::new(1.0, t.text));
        let label = match s.celsius.map(|c| unit.from_celsius(c)).filter(|v| v.is_finite()) {
            Some(v) => {
                let p = to_screen(s.distance, v);
                painter.circle(p, 4.0, t.accent, Stroke::new(1.5, t.text));
                format!("{:.1} px   {v:.1} {sym}", s.distance)
            }
            None => format!("{:.1} px   no temperature", s.distance),
        };
        let right = x > plot.center().x;
        let at = pos2(if right { x - 6.0 } else { x + 6.0 }, plot.top() + 4.0);
        let galley = painter.layout_no_wrap(label, small, t.text);
        let r = Rect::from_min_size(if right { at - vec2(galley.size().x, 0.0) } else { at }, galley.size()).expand(3.0);
        painter.rect_filled(r, 3.0, t.card);
        painter.galley(r.min + vec2(3.0, 3.0), galley, t.text);
    }
    hovered
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_round_and_ticks_cover_the_range() {
        for (span, count) in [(0.37f32, 5.0f32), (12.0, 5.0), (950.0, 6.0), (3.0, 4.0)] {
            let step = nice_step(span, count);
            let mantissa = step / 10f32.powf(step.log10().floor());
            assert!([1.0f32, 2.0, 5.0, 10.0].iter().any(|m| (m - mantissa).abs() < 1e-3), "{step}");
            let t = ticks(0.0, span, step);
            assert!(t.len() >= 2 && t.len() <= 12, "{span}: {t:?}");
            assert!(t.windows(2).all(|w| w[1] > w[0]));
        }
    }

    #[test]
    fn an_incomplete_profile_always_says_so_and_claims_only_its_sampled_part() {
        let stats = Some((30.0, 10.0, 20.0));
        // Complete: no warning, whatever the temperatures.
        for s in [stats, None] {
            assert!(summary("P", s, "°C", 50.0, 50.0, true).1.is_none());
        }
        assert!(summary("P", None, "°C", 50.0, 50.0, true).0.contains("no temperatures along it"));
        // Incomplete: always warned, with or without temperatures in the sampled part (e.g. a start off the image).
        for s in [stats, None] {
            let (header, warning) = summary("P", s, "°C", 99_999.0, 99_999.4, false);
            let warning = warning.expect("warned");
            assert!(warning.contains("99999.0") && warning.contains("99999.4"), "{warning}");
            assert!(!header.contains("along it"), "{header}");
        }
        assert!(summary("P", None, "°C", 99_999.0, 120_000.0, false).0.contains("in the sampled part"));
        assert!(summary("P", stats, "°C", 99_999.0, 120_000.0, false).0.contains("length 120000.0 px"));
    }

    #[test]
    fn corners_are_where_the_polyline_turns() {
        let shape = Shape::Polyline { points: vec![(0.0, 0.0), (3.0, 4.0), (3.0, 10.0), (0.0, 10.0)] };
        assert_eq!(corner_distances(&shape), vec![5.0, 11.0]);
        assert!(corner_distances(&Shape::Line { x1: 0.0, y1: 0.0, x2: 1.0, y2: 1.0 }).is_empty());
    }
}
