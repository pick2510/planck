//! The Report tab (beside the thermal image; View › Report): the page as it will be saved, its blocks moved and
//! resized on it with the pointer or the keys, and in the inspector the paper, the layout, the blocks, the chosen
//! block, the notes and Save. Every change is a command (`report.set`, `report.paper`, `notes.set`, …), so the page is
//! the one `planck-cli report` and MCP make.

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, TextureHandle, Vec2, pos2, vec2};
use planck_engine::report::{self, Block, Kind, Layout, Orientation, Paper, Target};
use planck_thermogram::measure::Shape;
use serde_json::{Value, json};

use super::inspector::card;
use super::tools::{self, PANE_WIDTH};
use super::{App, Export, named};
use crate::icons::Icon;
use crate::theme;
use crate::widgets::{self, Look};

/// The side of a block's resize handle, points.
const HANDLE: f32 = 9.0;
/// The smallest block made by dragging, millimetres.
const MIN_MM: f32 = 5.0;
/// Blocks snap to this, millimetres.
const SNAP_MM: f32 = 0.5;
/// The preview is drawn again at most this often while the page keeps changing, seconds.
const REDRAW: f64 = 0.2;
/// The most the page is enlarged beyond fitting the tab.
pub(super) const MAX_ZOOM: f32 = 8.0;
/// The most pixels the preview is drawn with (beyond, it is enlarged as drawn): a page zoomed far in is drawn again
/// in a moment, not seconds.
const MAX_PREVIEW_PIXELS: f32 = 16.0e6;

/// The Report tab's state.
#[derive(Default)]
pub(super) struct ReportPage {
    /// The Report tab is there (opened by View › Report or `ui.report`, closed by its ×).
    pub tab: bool,
    /// The Report tab is shown (else the thermal image's).
    pub open: bool,
    /// How far the page is enlarged beyond fitting the tab, 1 to [`MAX_ZOOM`] (0, as made: fitted), and how far its
    /// middle is moved from the tab's, points.
    pub zoom: f32,
    pub pan: Vec2,
    /// A zoom asked for from the ribbon or the keys while the tab shows (`None` inside: fit), done when the page is
    /// drawn (which knows the room).
    pub zoom_by: Option<Option<super::ZoomBy>>,
    /// The page as last shown, points a millimetre (for the status bar).
    pub shown_scale: f32,
    /// The preview, the pixels a millimetre it was drawn at, and the page it shows
    /// ([`planck_engine::Session::report_fingerprint`]).
    texture: Option<(TextureHandle, f32, u64)>,
    /// When the preview was last drawn (seconds, egui's clock): drawn again at most every [`REDRAW`] while the
    /// page keeps changing (a field dragged).
    drawn_at: f64,
    /// What the page showed when last asked ([`planck_engine::Session::report_fingerprint`]) and when: asked at
    /// most every [`REDRAW`] (it goes through the whole analysis), at once after a change made here.
    page: Option<(u64, f64)>,
    /// When it was asked the time before (the preview may have asked in this very frame, before a change).
    asked_before: f64,
    /// The block chosen, by its place in the layout.
    selected: Option<usize>,
    /// The chosen block's card is to be scrolled into view (it was chosen on the page).
    reveal: bool,
    /// The layout the block was chosen on, or left by the tab's own last change ([`layout_hash`]): replaced
    /// otherwise (a script's `report.set`), the number may name another block, so the choice goes.
    chosen_on: Option<u64>,
    /// A block being moved or resized with the pointer.
    drag: Option<Drag>,
    /// The tool chosen in the tool pane: a block kind, drawn on the page by a drag (a click places it at its usual
    /// size); none: Select.
    pub tool: Option<Kind>,
    /// A block being drawn with the block tool: the corner pressed and the one under the pointer (millimetres, on
    /// the page), with the file and analysis it was begun on. (Let go of, by Esc or another file, the same press
    /// draws nothing more: one is begun only in the frame the button goes down.)
    sketch: Option<Sketch>,
    /// A menu or list was open as the frame began: a press now closes it (the pane, drawn before the page, may
    /// have closed it already), it draws nothing.
    menu_was_open: bool,
    /// The finger down first (the one that moves the pointer), while it is.
    finger: Option<egui::TouchId>,
    /// That finger was taken back by the system in this frame (no release follows), and no press came after: this
    /// frame's press was that finger's, and nothing begins from it. (A press after it, whichever finger or mouse
    /// and whether before or after its finger's start, which the browser sends in that order, is its own.)
    press_taken_back: bool,
    /// The page's widget, where, and on which layer, if drawn in the last frame (only until the next begins): egui's
    /// drag of it outlives a finger taken back. (Not shown, another tab's widget is where it was.)
    page_widget: Option<(egui::Id, egui::Rect, egui::LayerId)>,
    /// A press on the page in this frame, after the finger dragging it was taken back: egui still drags the page,
    /// and that press begins the move.
    retake: bool,
    /// A title's or text's text as typed, while its field has focus (a text block's may be empty there, though it
    /// is set only with text): (block, text).
    text: Option<(usize, String)>,
    /// A custom paper's width and height as shown (millimetres), while being dragged or typed: set when let go,
    /// as each change scales the blocks with the page.
    paper_size: Option<(f32, f32)>,
    /// The file and analysis the window's choices belong to ([`planck_engine::Session::generation`],
    /// [`planck_engine::Session::measurements_generation`]).
    shown: (u64, u64),
    /// In a browser: a template was asked for; the page shows its picker.
    pub template_requested: bool,
    /// In a browser: the file and analysis a template is being picked for (as `shown`).
    pub template_for: Option<(u64, u64)>,
}

#[derive(Clone, Copy)]
struct Sketch {
    from: [f32; 2],
    to: [f32; 2],
    on: (u64, u64),
    /// The page's size it was begun on: another paper or orientation meanwhile lets go of it.
    page: (f32, f32),
    /// The touch drawing it, if a finger is: its cancelling lets go of it (another finger's doesn't).
    touch: Option<egui::TouchId>,
}

impl Sketch {
    /// The block drawn: `[x, y, w, h]` between the two corners, on the grid, kept on a `page` (width, height). A
    /// side drawn shorter than [`MIN_MM`] is made that long (a thin block, as drawn, not a block of another size).
    fn rect(&self, page: (f32, f32)) -> [f32; 4] {
        let ([x0, y0], [x1, y1]) = (self.from, self.to);
        // The far side snapped, but not past the page's edge (a paper not a multiple of the grid).
        let side = |a: f32, b: f32, room: f32| {
            let lo = snap(a.min(b)).clamp(0.0, room);
            let hi = snap(a.max(b)).min(room);
            let len = (hi - lo).max(MIN_MM.min(room));
            (lo.min(room - len).max(0.0), len)
        };
        let ((x, w), (y, h)) = (side(x0, x1, page.0), side(y0, y1, page.1));
        [x, y, w, h]
    }

    /// Drawn so small both ways that it was meant as a click.
    fn tiny(&self) -> bool {
        (self.to[0] - self.from[0]).abs() < MIN_MM && (self.to[1] - self.from[1]).abs() < MIN_MM
    }
}

#[derive(Clone, Copy)]
struct Drag {
    block: usize,
    resize: bool,
    /// The block's `[x, y, w, h]` when the drag began, millimetres.
    from: [f32; 4],
    /// Where it is now.
    to: [f32; 4],
    /// The layout it began on: let go on another (a template come meanwhile), it is dropped.
    layout: u64,
    /// The finger moving it, if one is: taken back by the system (no release follows), it is dropped.
    touch: Option<egui::TouchId>,
}

/// A layout's identity, to tell whether it was replaced.
fn layout_hash(l: &Layout) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    l.to_json().to_string().hash(&mut h);
    h.finish()
}

/// A block kind's name in the window.
pub(super) fn kind_label(k: Kind) -> &'static str {
    match k {
        Kind::Title => "Title",
        Kind::Thermal => "Thermal image",
        Kind::Photo => "Photo",
        Kind::Overlay => "Overlay",
        Kind::ColourBar => "Colour bar",
        Kind::Measurements => "Measurements",
        Kind::Differences => "Differences",
        Kind::Formulas => "Formulas",
        Kind::Profile => "Profile",
        Kind::Histogram => "Histogram",
        Kind::Parameters => "Parameters",
        Kind::Provenance => "Source",
        Kind::Notes => "Notes",
        Kind::Text => "Text",
    }
}

/// A block kind's icon in the tool pane.
pub(super) fn kind_icon(k: Kind) -> Icon {
    match k {
        Kind::Title => Icon::BlockTitle,
        Kind::Thermal => Icon::ViewThermal,
        Kind::Photo => Icon::ViewVisible,
        Kind::Overlay => Icon::ViewOverlay,
        Kind::ColourBar => Icon::BlockColourBar,
        Kind::Measurements => Icon::BlockMeasurements,
        Kind::Differences => Icon::BlockDifferences,
        Kind::Formulas => Icon::BlockFormulas,
        Kind::Profile => Icon::Profile,
        Kind::Histogram => Icon::BlockHistogram,
        Kind::Parameters => Icon::BlockParameters,
        Kind::Provenance => Icon::BlockProvenance,
        Kind::Notes => Icon::BlockNotes,
        Kind::Text => Icon::BlockText,
    }
}

/// The block kinds as the tool pane groups them on the Report tab: text, pictures, tables, charts, the file's
/// details. One slot each, showing the kind last added of its group; the others in its flyout.
pub(super) const BLOCK_GROUPS: [&[Kind]; 5] = [
    &[Kind::Title, Kind::Text, Kind::Notes],
    &[Kind::Thermal, Kind::Photo, Kind::Overlay, Kind::ColourBar],
    &[Kind::Measurements, Kind::Differences, Kind::Formulas],
    &[Kind::Profile, Kind::Histogram],
    &[Kind::Parameters, Kind::Provenance],
];

fn paper_label(p: Paper) -> &'static str {
    match p {
        Paper::A4 => "A4",
        Paper::Letter => "US Letter",
        Paper::Custom { .. } => "Custom",
    }
}

/// `v` to the nearest step of [`SNAP_MM`].
fn snap(v: f32) -> f32 {
    (v / SNAP_MM).round() * SNAP_MM
}

/// `[x, y, w, h]` moved (or resized) by `d` millimetres, kept on a `page` (width, height).
fn dragged(from: [f32; 4], d: Vec2, resize: bool, page: (f32, f32)) -> [f32; 4] {
    let [x, y, w, h] = from;
    if resize {
        let w = snap(w + d.x).clamp(MIN_MM.min(w), (page.0 - x).max(MIN_MM.min(w)));
        let h = snap(h + d.y).clamp(MIN_MM.min(h), (page.1 - y).max(MIN_MM.min(h)));
        [x, y, w, h]
    } else {
        let x = snap(x + d.x).clamp(0.0, (page.0 - w).max(0.0));
        let y = snap(y + d.y).clamp(0.0, (page.1 - h).max(0.0));
        [x, y, w, h]
    }
}

/// `[x, y, w, h]` moved by `d` millimetres (the keys: a block placed off the grid stays off it, to a hundredth of a
/// millimetre), kept on a `page` (width, height). Only the side moved is kept on it: a block partly off the page
/// (a smaller paper) isn't pulled across by a key moving it the other way.
fn nudged([x, y, w, h]: [f32; 4], d: Vec2, page: (f32, f32)) -> [f32; 4] {
    // Rounded to a hundredth of a millimetre, so steps don't gather float error (`+ 0.0`: never -0).
    let r = |v: f32| (v * 100.0).round() / 100.0 + 0.0;
    let along = |at: f32, by: f32, room: f32| if by == 0.0 { at } else { r(at + by).clamp(0.0, room.max(0.0)) + 0.0 };
    [along(x, d.x, page.0 - w), along(y, d.y, page.1 - h), w, h]
}

/// Where a new block of `kind` goes on a page (width, height): in the middle, of a size that suits it.
fn new_block(kind: Kind, page: (f32, f32)) -> Block {
    // 15 mm from the edges, less on a small page (a fitted one): never without a size.
    let margin = (page.0.min(page.1) / 10.0).min(15.0);
    let w = (page.0 - 2.0 * margin).min(match kind {
        Kind::Title | Kind::ColourBar | Kind::Measurements => 180.0,
        _ => 90.0,
    });
    let h = match kind {
        Kind::Title => 14.0,
        Kind::ColourBar => 16.0,
        Kind::Text | Kind::Notes => 30.0,
        Kind::Thermal | Kind::Photo | Kind::Overlay => w * 0.75,
        _ => 60.0,
    }
    .min(page.1 - 2.0 * margin);
    let mut b = Block::new(kind, [snap((page.0 - w) / 2.0), snap((page.1 - h) / 2.0), w, h]);
    // A text block holds text: one to type over.
    if kind == Kind::Text {
        b.text = Some("Text".to_owned());
    }
    b
}

/// A new block of `kind` with its top left corner at `at` (millimetres), kept on a `page` (width, height).
fn new_block_at(kind: Kind, page: (f32, f32), at: [f32; 2]) -> Block {
    let mut b = new_block(kind, page);
    let [_, _, w, h] = b.at;
    b.at = [snap(at[0]).clamp(0.0, (page.0 - w).max(0.0)), snap(at[1]).clamp(0.0, (page.1 - h).max(0.0)), w, h];
    b
}

impl App {
    /// The tool pane while the Report tab shows: Select, then the blocks as tools, grouped. A block chosen is drawn
    /// on the page by a drag, or placed at its usual size by a click; it stays chosen until Select or Esc.
    pub(super) fn block_pane(&mut self, ui: &mut egui::Ui) {
        let t = theme::tokens(ui.ctx());
        self.place = "Tools".to_owned();
        let mut chosen = None;
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let select = Look {
                icon: Icon::Select,
                label: "Select tool",
                hint: "Select: click a block on the page to choose it, drag it to move it or its corner to resize it".to_owned(),
                disabled: None,
                selected: self.report_page.tool.is_none(),
            };
            if widgets::icon_button(ui, select).clicked() {
                chosen = Some(None);
            }
            let (r, _) = ui.allocate_exact_size(vec2(PANE_WIDTH - 12.0, 7.0), Sense::hover());
            ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, t.border));
            let disabled = self.reason("report.set");
            for (k, group) in BLOCK_GROUPS.iter().enumerate() {
                // The group's tool while it is chosen, else its kind last chosen or added.
                let tool = self.report_page.tool.filter(|t| group.contains(t));
                let shown = tool.unwrap_or_else(|| self.slots.blocks.get(k).copied().unwrap_or(Kind::Title));
                let name = format!("{} block tool", kind_label(shown));
                let more = if group.len() > 1 { " · right-click or hold for the others" } else { "" };
                let hint = format!("{}: drag on the page to draw it, or click there for its usual size{more}", kind_label(shown));
                let on = self.report_page.tool == Some(shown);
                let look = Look { icon: kind_icon(shown), label: &name, hint, disabled, selected: on };
                let tools::Slot { response: r, open, choose: click } = tools::slot(ui, look, group.len() > 1);
                if click {
                    chosen = Some(Some(shown));
                }
                let picked = tools::flyout(&r, open, |ui| {
                    let mut picked = None;
                    for &kind in *group {
                        if tools::row(ui, kind_icon(kind), kind_label(kind), None, kind == shown, disabled).clicked() {
                            picked = Some(kind);
                        }
                    }
                    picked
                });
                if let Some(kind) = picked.flatten() {
                    chosen = Some(Some(kind));
                }
            }
        });
        if let Some(tool) = chosen {
            self.set_block_tool(tool);
        }
    }

    /// The Report tab's tool: a block kind, or none for Select.
    pub fn report_tool(&self) -> Option<Kind> {
        self.report_page.tool
    }

    /// Chooses the Report tab's tool: a block kind (its group's slot shows it from now on), or Select. A block being
    /// drawn is let go of.
    pub(super) fn set_block_tool(&mut self, tool: Option<Kind>) {
        if let Some(k) = tool
            && let Some(g) = BLOCK_GROUPS.iter().position(|g| g.contains(&k))
            && let Some(slot) = self.slots.blocks.get_mut(g)
        {
            *slot = k;
        }
        self.report_page.tool = tool;
        self.report_cancel_sketch();
        // A block being moved with Select (a tool chosen from the keyboard mid-drag) stays where it was.
        if tool.is_some() {
            self.report_page.drag = None;
        }
    }

    /// Shows the Report tab, opened if closed, or the thermal image's (`ui.report`; the report's stays).
    ///
    /// Shown, a shape half drawn on the picture is let go of (its keys are the page's now; the tool stays, for when
    /// the thermal image shows again), and the inspector shows: the report's settings are there.
    pub(super) fn toggle_report(&mut self, on: Option<bool>) {
        self.report_page.open = on.unwrap_or(!self.report_page.open);
        self.report_page.tab |= self.report_page.open;
        // Hidden, a block being moved on it stays where it was.
        if !self.report_page.open {
            self.report_page.drag = None;
            self.report_page.sketch = None;
            // A zoom asked for while a block was moved: not for the page shown again later.
            self.report_page.zoom_by = None;
        }
        self.report_page.text = None;
        if self.report_page.open {
            self.compare.open = false;
            self.cancel_drawing();
            if !self.inspector {
                self.run_ui("ui.inspector", &json!({ "on": true }));
            }
        }
    }

    /// Closes the Report tab (its ×, `ui.closeReport`): the thermal image shows, its tab alone.
    pub(super) fn close_report(&mut self) {
        self.report_page.tab = false;
        self.report_page.open = false;
        self.report_page.selected = None;
        self.report_page.drag = None;
        self.report_page.sketch = None;
        self.report_page.zoom_by = None;
        self.report_page.text = None;
        // (Its page's picture too: drawn again when it opens.)
        self.report_page.texture = None;
    }

    /// The file and analysis shown: the tab's choices (the block chosen, a text being typed) belong to them.
    pub(super) fn report_shown(&self) -> (u64, u64) {
        (self.session.generation(), self.session.measurements_generation())
    }

    /// The layout changed on the tab or in its cards: set by `report.set`.
    fn set_layout(&mut self, layout: &Layout) {
        self.run("report.set", &json!({ "layout": layout.to_json() }));
    }

    /// The choices made on the Report tab (the block chosen, a text being typed) belong to the file and analysis
    /// shown: another file, or an analysis applied or gone back from, drops them. Each frame, whichever tab shows.
    pub(super) fn report_follow(&mut self) {
        if self.report_page.shown != self.report_shown() {
            self.report_page.selected = None;
            self.report_page.drag = None;
            self.report_page.zoom_by = None;
            self.report_page.text = None;
            self.report_page.paper_size = None;
            self.report_page.page = None;
            // A block being drawn on the page before goes: this is another page.
            self.report_cancel_sketch();
            self.report_page.shown = self.report_shown();
        }
        // The layout changed but by the tab, or the block gone: the choice goes with it.
        if self.report_page.selected.is_some() {
            let layout = self.session.report_layout();
            let gone = self.report_page.selected.zip(layout.as_ref().map(|l| l.blocks.len())).is_none_or(|(i, n)| i >= n);
            if gone || layout.as_ref().map(layout_hash) != self.report_page.chosen_on {
                self.report_deselect();
            }
        }
    }

    /// The Report tab: the page, as large as the room allows.
    pub(super) fn report_tab(&mut self, ui: &mut egui::Ui) {
        // A card to bring into view only while the inspector shows (not later, when it is shown again).
        self.report_page.reveal &= self.inspector;
        let Some(layout) = self.session.report_layout() else {
            ui.centered_and_justified(|ui| ui.label("Open a thermogram first: its report is laid out here."));
            return;
        };
        let t = theme::tokens(ui.ctx());
        let mut action = self.report_preview(ui, &layout, &t);
        if action.is_none() {
            action = self.report_keys(ui.ctx(), &layout);
        }
        if let Some(a) = action {
            self.report_do(ui.ctx(), a, layout);
        }
    }

    /// The report's cards, first in the inspector while the Report tab shows.
    pub(super) fn report_cards(&mut self, ui: &mut egui::Ui, hidden: &[super::Card]) {
        let Some(layout) = self.session.report_layout() else { return };
        if let Some(a) = self.report_controls(ui, &layout, hidden) {
            self.report_do(&ui.ctx().clone(), a, layout);
        }
    }

    /// The chosen block moved by the arrow keys (1 mm, 10 mm with Shift) or removed by Delete or Backspace, unless a
    /// field, a list or a window has the keys.
    fn report_keys(&self, ctx: &egui::Context, layout: &Layout) -> Option<Action> {
        if !self.report_has_arrows(ctx) {
            return None;
        }
        let i = self.report_page.selected?;
        let b = layout.blocks.get(i)?;
        let (remove, d) = ctx.input(|k| {
            let step = if k.modifiers.shift { 10.0 } else { 1.0 };
            let on = |key| if k.key_pressed(key) { step } else { 0.0 };
            let d = vec2(on(egui::Key::ArrowRight) - on(egui::Key::ArrowLeft), on(egui::Key::ArrowDown) - on(egui::Key::ArrowUp));
            (k.key_pressed(egui::Key::Delete) || k.key_pressed(egui::Key::Backspace), d)
        });
        if remove {
            return Some(Action::Remove(i));
        }
        let to = nudged(b.at, d, layout.size_mm());
        (d != Vec2::ZERO && to != b.at).then_some(Action::Place(i, to))
    }

    /// Whether the keys move or remove the chosen block (on the Report tab, nothing else having them: a field, now
    /// or last frame, a list, a window, a drag, a drawing); then the arrows don't go through the folder.
    pub(super) fn report_has_arrows(&self, ctx: &egui::Context) -> bool {
        // (Asked to save the analysis before leaving a file: the question has the keys.)
        let window_open = self.show_shortcuts || self.show_about || self.export_choice.is_some() || self.leave.is_some();
        let focused = ctx.memory(|m| m.focused().is_some());
        self.report_page.open
            && self.report_page.selected.is_some()
            && !(self.keyboard_busy || focused || window_open || egui::Popup::is_any_open(ctx))
            && !self.report_pointer_busy()
            && !self.drawing_begun()
    }

    /// After the frame: with the button let go, a block being drawn is over (on the page, it was added), and the
    /// next press may draw again.
    pub(super) fn report_sketch_end(&mut self, ctx: &egui::Context) {
        // (Let go and pressed again in one frame: the new press's drawing stays.)
        if ctx.input(|i| !i.pointer.primary_down()) {
            self.report_page.sketch = None;
        }
    }

    /// Before the frame draws anything: notes whether a menu or list is open, and follows the fingers. A block
    /// being moved by a finger the system takes back (no release follows) stays where it was. egui, which would
    /// hold on to the page until a release, lets go of it too, so the next finger can move a block; or, when
    /// another finger pressed after it in this frame, that press begins the move.
    pub(super) fn report_frame_begins(&mut self, ctx: &egui::Context) {
        self.report_page.menu_was_open = egui::Popup::is_any_open(ctx);
        self.report_page.press_taken_back = false;
        self.report_page.retake = false;
        // The pointer's finger was taken back in this frame; and the presses after that.
        let (mut taken_back, mut pressed_after) = (false, Vec::new());
        ctx.input(|i| {
            for e in &i.events {
                let page = &mut self.report_page;
                let (id, phase) = match e {
                    egui::Event::Touch { id, phase, .. } => (*id, *phase),
                    egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, .. } => {
                        if taken_back {
                            pressed_after.push(*pos);
                        }
                        continue;
                    }
                    _ => continue,
                };
                match phase {
                    egui::TouchPhase::Start if page.finger.is_none() => page.finger = Some(id),
                    egui::TouchPhase::Start | egui::TouchPhase::Move => {}
                    egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                        if page.finger == Some(id) {
                            page.finger = None;
                            if phase == egui::TouchPhase::Cancel {
                                // (A press before this belonged to a finger now gone.)
                                taken_back = true;
                                pressed_after.clear();
                            }
                        }
                        if phase == egui::TouchPhase::Cancel {
                            if page.drag.is_some_and(|d| d.touch == Some(id)) {
                                page.drag = None;
                            }
                            if page.sketch.is_some_and(|s| s.touch == Some(id)) {
                                page.sketch = None;
                            }
                        }
                    }
                }
            }
        });
        self.report_page.press_taken_back = taken_back && pressed_after.is_empty();
        // egui would hold on to the page, dragged or about to be (the browser sends no `PointerGone` to end that):
        // it lets go, unless the frame's last press, after the cancel, is on the page again (not on a panel beside
        // it or a window over it). Then the page follows that press, whatever egui made of the cancelled press (a
        // field beside the page it was on, dragged as the pointer jumped to the new press, the button still down to
        // egui).
        if let Some((id, rect, layer)) = self.report_page.page_widget.take()
            && taken_back
        {
            let dragged = ctx.dragged_id();
            if pressed_after.last().is_some_and(|&p| rect.contains(p) && ctx.layer_id_at(p) == Some(layer)) {
                if dragged == Some(id) {
                    self.report_page.retake = true;
                } else if ctx.input(|i| i.pointer.primary_down()) {
                    ctx.set_dragged_id(id);
                } else {
                    // (Let go in this frame too, a tap: nothing to follow.)
                    ctx.stop_dragging();
                }
            } else if dragged.is_none_or(|d| d == id) {
                ctx.stop_dragging();
            }
        }
    }

    /// The pointer is busy on the Report tab: a block being moved, resized or drawn on the page.
    pub(super) fn report_pointer_busy(&self) -> bool {
        self.report_page.drag.is_some() || self.report_page.sketch.is_some()
    }

    /// Lets go of a block being drawn (Esc, another tool): nothing added. Whether one was.
    pub(super) fn report_cancel_sketch(&mut self) -> bool {
        self.report_page.sketch.take().is_some()
    }

    /// Esc on the Report tab with a block tool chosen: back to Select. Whether it was one.
    pub(super) fn report_tool_off(&mut self) -> bool {
        let on = self.report_page.tool.is_some();
        self.set_block_tool(None);
        on
    }

    /// A block is chosen on the Report tab.
    pub(super) fn report_page_selected(&self) -> bool {
        self.report_page.selected.is_some()
    }

    /// No block chosen any more (Esc).
    pub(super) fn report_deselect(&mut self) {
        self.report_page.selected = None;
        self.report_page.text = None;
        self.report_page.reveal = false;
    }

    /// Does what was chosen on the tab or in its cards, and has the page drawn again.
    fn report_do(&mut self, ctx: &egui::Context, a: Action, layout: Layout) {
        self.report_action(a, layout);
        // The layout as the tab left it: the block chosen (one added, brought to the front) is on it.
        self.report_page.chosen_on = self.session.report_layout().as_ref().map(layout_hash);
        // The page and its outlines drawn as they are now, without waiting for the pointer to move: asked at once
        // unless asked within the last REDRAW (a field dragged changes it every frame), when the repaint already
        // due at the interval's end asks for the last change.
        // (The preview, drawn before, may have asked in this frame: then the ask before that counts.)
        let now = ctx.input(|i| i.time);
        let last = match self.report_page.page {
            Some((_, at)) if at == now => self.report_page.asked_before,
            Some((_, at)) => at,
            None => f64::NEG_INFINITY,
        };
        if now - last >= REDRAW {
            // Asked again next frame, its time kept as the ask before (so a field dragged waits).
            self.report_page.asked_before = now;
            self.report_page.page = None;
        }
        ctx.request_repaint();
    }

    /// The wheel (or a pinch) over the tab zooms the page about the pointer, from fitting the tab to [`MAX_ZOOM`]
    /// times that; sideways scrolling, a drag beside the page or one with the middle button moves it; the zoom asked
    /// for from the ribbon is done (1:1: the paper as large as it is). The page (`paper` millimetres, fitted at `fit`
    /// points a millimetre) is kept from leaving the tab.
    fn report_zoom_input(&mut self, ui: &egui::Ui, area: Rect, back: &egui::Response, paper: Vec2, fit: f32) {
        let fitted = paper * fit;
        let page = &mut self.report_page;
        let (mut zoom, mut pan) = (page.zoom.max(1.0), page.pan);
        // Not while a block is moved or drawn: it follows the pointer at the scale it began at (a zoom asked for
        // meanwhile waits).
        let busy = page.drag.is_some() || page.sketch.is_some();
        let zoom_about = |to: f32, about: Pos2, pan: &mut Vec2, zoom: &mut f32| {
            let to = to.clamp(1.0, MAX_ZOOM);
            let center = area.center() + *pan;
            *pan = about + (center - about) * (to / *zoom) - area.center();
            *zoom = to;
        };
        match if busy { None } else { page.zoom_by.take() } {
            Some(None) => (zoom, pan) = (1.0, Vec2::ZERO),
            Some(Some(super::ZoomBy::Factor(f))) => zoom_about(zoom * f, area.center(), &mut pan, &mut zoom),
            // The paper as large as it is: 96 points an inch.
            Some(Some(super::ZoomBy::Actual)) => zoom_about(96.0 / 25.4 / fit, area.center(), &mut pan, &mut zoom),
            None => {}
        }
        let over = ui.input(|i| i.pointer.hover_pos()).filter(|p| area.contains(*p) && ui.ctx().layer_id_at(*p) == Some(ui.layer_id()));
        if let Some(cursor) = over.filter(|_| !busy) {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
            let factor = (scroll.y * 0.002).exp() * pinch;
            if (factor - 1.0).abs() > 1e-4 {
                zoom_about(zoom * factor, cursor, &mut pan, &mut zoom);
            }
            pan.x += scroll.x;
        }
        if back.dragged() {
            pan += back.drag_delta();
        }
        let free = ((fitted * zoom - area.size()) / 2.0).max(Vec2::ZERO);
        page.pan = vec2(pan.x.clamp(-free.x, free.x), pan.y.clamp(-free.y, free.y));
        page.zoom = zoom;
    }

    /// The page, its blocks outlined; dragging one moves it, its corner's handle resizes it.
    fn report_preview(&mut self, ui: &mut egui::Ui, layout: &Layout, t: &theme::Tokens) -> Option<Action> {
        let (pw, ph) = layout.size_mm();
        // The tab's room: dragged where the page isn't (or with the middle button anywhere), it moves the page.
        let area = ui.available_rect_before_wrap();
        // The inspector's and the folder strip's resize handles reach into the tab: their strips are left to them, or
        // a press there would move the page instead of resizing the pane (as the picture's canvas does).
        let grab = ui.style().interaction.resize_grab_radius_side;
        let handle = if self.inspector { grab } else { 0.0 };
        let below = if self.strip_shown() && self.strip_room { grab } else { 0.0 };
        let input = area.with_max_x(area.max.x - handle).with_max_y(area.max.y - below);
        let back = ui.allocate_rect(input, Sense::drag());
        // Fitted: as large as the room allows within a margin, however large the paper (a small guard only against no
        // room at all); zoomed in, it reaches the tab's edges.
        let room = area.size() - vec2(36.0, 36.0);
        let fit = (room.x / pw).min(room.y / ph).max(0.01);
        self.report_zoom_input(ui, area, &back, vec2(pw, ph), fit);
        let scale = fit * self.report_page.zoom.max(1.0);
        self.report_page.shown_scale = scale;
        let rect = Rect::from_center_size(area.center() + self.report_page.pan, vec2(pw, ph) * scale);
        let response = ui.interact(rect.intersect(input), ui.scope_id().with("report page"), Sense::click_and_drag());
        self.report_page.page_widget = Some((response.id, rect.intersect(input), ui.layer_id()));
        response.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Image, true, "Report page"));
        // Drawn at the screen's pixels (at most 600 dpi), again when what it shows changed (however it
        // changed: a command, a file dropped, background work done) or the window grew; not while a block is dragged.
        // (Never more pixels a side than the renderer takes: a long, narrow page.)
        #[allow(clippy::cast_precision_loss)] // a few thousand
        let max_side = ui.ctx().input(|i| i.max_texture_side).max(1) as f32;
        let k = (scale * ui.ctx().pixels_per_point()).min(max_side / pw.max(ph)).min((MAX_PREVIEW_PIXELS / (pw * ph)).sqrt());
        let now = ui.input(|i| i.time);
        let page = match self.report_page.page {
            Some((page, at)) if now - at < REDRAW => {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(at + REDRAW - now));
                page
            }
            _ => {
                let page = self.session.report_fingerprint();
                if let Some((_, at)) = self.report_page.page {
                    self.report_page.asked_before = at;
                }
                self.report_page.page = Some((page, now));
                page
            }
        };
        let redraw = match &self.report_page.texture {
            None => true,
            Some((_, at, shows)) => *shows != page || (k / at - 1.0).abs() > 0.15,
        };
        if redraw && self.report_page.drag.is_none() {
            let wait = self.report_page.drawn_at + REDRAW - now;
            if self.report_page.texture.is_some() && wait > 0.0 {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(wait));
            } else {
                self.report_page.drawn_at = now;
                match self.session.report_preview(k) {
                    Ok((w, h, rgba)) => {
                        let image = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                        match &mut self.report_page.texture {
                            Some((tex, at, shows)) => {
                                tex.set(image, egui::TextureOptions::LINEAR);
                                (*at, *shows) = (k, page);
                            }
                            None => {
                                let tex = ui.ctx().load_texture("report page", image, egui::TextureOptions::LINEAR);
                                self.report_page.texture = Some((tex, k, page));
                            }
                        }
                    }
                    // Said once for this page, not again every redraw: marked as drawn.
                    Err(e) => {
                        self.session.status = format!("error: {e}");
                        if let Some((_, at, shows)) = &mut self.report_page.texture {
                            (*at, *shows) = (k, page);
                        }
                    }
                }
            }
        }
        let painter = ui.painter_at(area);
        painter.rect_filled(rect, 0.0, Color32::WHITE);
        if let Some((tex, _, _)) = &self.report_page.texture {
            painter.image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        painter.rect_stroke(rect, 0.0, Stroke::new(1.0, t.border), egui::StrokeKind::Outside);
        let to_screen = |[x, y, w, h]: [f32; 4]| Rect::from_min_size(rect.min + vec2(x, y) * scale, vec2(w, h) * scale);
        let handle = |r: Rect| Rect::from_center_size(r.right_bottom(), Vec2::splat(HANDLE));
        // The block under the pointer: the selected one's handle first, then the topmost (drawn last).
        let selected = self.report_page.selected;
        let hit = |p: Pos2| -> Option<(usize, bool)> {
            if let Some(i) = selected
                && let Some(b) = layout.blocks.get(i)
                && handle(to_screen(b.at)).expand(2.0).contains(p)
            {
                return Some((i, true));
            }
            layout.blocks.iter().enumerate().rev().find(|(_, b)| to_screen(b.at).contains(p)).map(|(i, _)| (i, false))
        };
        let mut action = None;
        // A block tool chosen: a drag draws the block, a click places it at its usual size; the blocks under it
        // aren't chosen or moved (the tool does what its cursor says).
        // The middle button moves the page, over it too, whatever tool is chosen.
        if response.dragged_by(egui::PointerButton::Middle) {
            self.report_page.pan += response.drag_delta();
        }
        if let Some(kind) = self.report_page.tool.filter(|_| self.reason("report.set").is_none()) {
            let to_mm = |p: Pos2| [((p.x - rect.min.x) / scale).clamp(0.0, pw), ((p.y - rect.min.y) / scale).clamp(0.0, ph)];
            if response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
            let shown = self.report_shown();
            // From the primary button's press on the page to its release, whatever egui makes of it (a click, a
            // drag, a drag ended by another button): what was drawn decides, in millimetres, so a short drag on a
            // page shown small still draws.
            // This frame's primary presses and releases, in order (a slow frame can hold a whole gesture, and egui
            // keeps only the last of them): where the one being drawn was let go, where a new one was pressed, and
            // where that was let go.
            // (A drawing whose finger the system took back went as the frame began, `report_frame_begins`.)
            let (down, at, ended, mut began, began_ended) = ui.input(|i| {
                let (mut ended, mut began, mut began_ended) = (None, None, None);
                for e in &i.events {
                    if let egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, .. } = e {
                        match (*pressed, began) {
                            (true, _) => (began, began_ended) = (Some(*pos), None),
                            (false, None) => ended = ended.or(Some(*pos)),
                            (false, Some(_)) => began_ended = Some(*pos),
                        }
                    }
                }
                (i.pointer.primary_down(), i.pointer.interact_pos(), ended, began, began_ended)
            });
            // Pressed by a finger taken back in this same frame: nothing begins.
            if self.report_page.press_taken_back {
                began = None;
            }
            let touch = self.report_page.finger;
            // Too small both ways to be meant as a size: a click, at its usual size.
            let add = |s: Sketch| if s.tiny() { Action::AddAt(kind, s.from) } else { Action::AddRect(kind, s.rect((pw, ph))) };
            if self.report_page.sketch.is_some_and(|s| s.page != (pw, ph)) {
                self.report_page.sketch = None;
            }
            // The one being drawn: let go of where it was let go (its release lost: where the pointer is).
            if let Some(s) = &mut self.report_page.sketch {
                if let Some(p) = ended.or(at.filter(|_| began.is_none())) {
                    s.to = to_mm(p);
                }
                if ended.is_some() || !down && began.is_none() {
                    let s = *s;
                    self.report_page.sketch = None;
                    if s.on == shown {
                        action = Some(add(s));
                    }
                }
            }
            // A press on the page, where it was pressed (not on a window or menu over it, nor one closing a menu).
            // Let go in the same frame (a quick tap), it is added at once.
            if let Some(p) = began
                && rect.intersect(input).contains(p)
                && ui.ctx().layer_id_at(p) == Some(ui.layer_id())
                && !self.report_page.menu_was_open
                && !egui::Popup::is_any_open(ui.ctx())
            {
                let to = began_ended.or(at.filter(|_| down)).unwrap_or(p);
                let s = Sketch { from: to_mm(p), to: to_mm(to), on: shown, page: (pw, ph), touch };
                match began_ended {
                    Some(_) if !down => action = Some(add(s)),
                    _ => self.report_page.sketch = Some(s),
                }
            }
            // (Not while so small it would be a click: then it goes at its usual size, not as outlined.)
            if let Some(s) = self.report_page.sketch.filter(|s| !s.tiny()) {
                let r = to_screen(s.rect((pw, ph)));
                painter.rect_filled(r, 0.0, t.accent.gamma_multiply(0.12));
                painter.rect_stroke(r, 0.0, Stroke::new(2.0, t.accent), egui::StrokeKind::Inside);
            }
            // The blocks' outlines, the chosen one (the last drawn) in the accent colour, without the handle: the
            // tool draws, it doesn't resize.
            for (i, b) in layout.blocks.iter().enumerate() {
                let chosen = Some(i) == self.report_page.selected;
                let stroke = if chosen { Stroke::new(2.0, t.accent) } else { Stroke::new(1.0, t.accent.gamma_multiply(0.35)) };
                painter.rect_stroke(to_screen(b.at), 0.0, stroke, egui::StrokeKind::Inside);
            }
            return action;
        }
        if let Some(p) = response.hover_pos() {
            match hit(p) {
                Some((_, true)) => ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe),
                Some((i, false)) if Some(i) == self.report_page.selected => ui.ctx().set_cursor_icon(egui::CursorIcon::Grab),
                _ => {}
            }
        }
        let clicked = response.clicked().then(|| response.interact_pointer_pos().and_then(hit));
        // (The middle button's drag moves the page: above, before a block tool's.)
        // The block where the button went down (the pointer may be over another by the time a drag is told).
        let started = if response.drag_started_by(egui::PointerButton::Primary) || self.report_page.retake && response.dragged() {
            ui.input(|i| i.pointer.press_origin()).and_then(hit)
        } else {
            None
        };
        if let Some(on) = clicked {
            self.report_page.selected = on.map(|(i, _)| i);
            self.report_page.chosen_on = Some(layout_hash(layout));
            self.report_page.reveal = on.is_some();
        }
        // (Not by a finger the system took back in this same frame: no release would end it; egui let go of it as
        // the frame began.)
        let started = started.filter(|_| !self.report_page.press_taken_back);
        if let Some((i, resize)) = started
            && let Some(b) = layout.blocks.get(i)
        {
            self.report_page.reveal |= self.report_page.selected != Some(i);
            self.report_page.selected = Some(i);
            self.report_page.chosen_on = Some(layout_hash(layout));
            let touch = self.report_page.finger;
            self.report_page.drag = Some(Drag { block: i, resize, from: b.at, to: b.at, layout: layout_hash(layout), touch });
        }
        if let Some(d) = &mut self.report_page.drag {
            if response.dragged()
                && let (Some(now), Some(start)) = (response.interact_pointer_pos(), ui.input(|i| i.pointer.press_origin()))
            {
                d.to = dragged(d.from, (now - start) / scale, d.resize, (pw, ph));
            }
            if response.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
                let d = *d;
                self.report_page.drag = None;
                if d.to != d.from && d.layout == layout_hash(layout) {
                    action = Some(Action::Place(d.block, d.to));
                }
            }
        }
        // The blocks' outlines: faint, the chosen one in the accent colour with its handle, a dragged one where it
        // goes (the page shows it where it was until let go).
        for (i, b) in layout.blocks.iter().enumerate() {
            let chosen = Some(i) == self.report_page.selected;
            let at = self.report_page.drag.filter(|d| d.block == i).map_or(b.at, |d| d.to);
            let r = to_screen(at);
            let stroke = if chosen { Stroke::new(2.0, t.accent) } else { Stroke::new(1.0, t.accent.gamma_multiply(0.35)) };
            painter.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Inside);
            if chosen {
                painter.rect_filled(handle(r), 1.0, t.accent);
            }
        }
        action
    }

    /// The controls beside the page; what was chosen, done after the window is drawn.
    fn report_controls(&mut self, ui: &mut egui::Ui, layout: &Layout, hidden: &[super::Card]) -> Option<Action> {
        let mut action = None;
        let t = theme::tokens(ui.ctx());
        card(ui, "Report", hidden, false, |ui| self.paper_controls(ui, layout, &mut action));
        card(ui, "Blocks", hidden, false, |ui| {
            ui.label(egui::RichText::new("Click one on the page or here; drag it to move it, its corner to resize it, or move it with the arrow keys (Shift: 10 mm); Delete removes it.").color(t.muted).size(11.0));
            let width = ui.available_width();
            let r = egui::ComboBox::from_id_salt("report add").selected_text("Add a block…").width(width).height(420.0).show_ui(ui, |ui| {
                for k in Kind::ALL {
                    if ui.selectable_label(false, kind_label(k)).clicked() {
                        action = Some(Action::Add(k));
                    }
                }
            });
            named(r.response, "Add a block");
            // In a box of its own, so a long list doesn't push the rest out of sight.
            let mut chosen = None;
            egui::ScrollArea::vertical().id_salt("report blocks").max_height(150.0).show(ui, |ui| {
                ui.set_width(width);
                for (i, b) in layout.blocks.iter().enumerate() {
                    let mut name = kind_label(b.kind).to_owned();
                    if let Some(text) = b.text.as_deref().filter(|_| matches!(b.kind, Kind::Title | Kind::Text)) {
                        let short: String = text.chars().take(24).collect();
                        name = format!("{name}: {short}");
                    }
                    if ui.selectable_label(Some(i) == self.report_page.selected, name).clicked() {
                        chosen = Some(i);
                    }
                }
            });
            if let Some(i) = chosen {
                self.report_page.selected = Some(i);
                self.report_page.chosen_on = Some(layout_hash(layout));
            }
        });
        // The chosen block, named by its kind ("Thermal image block": not an image card's name).
        if let Some(i) = self.report_page.selected
            && let Some(b) = layout.blocks.get(i)
        {
            let title = format!("{} block", kind_label(b.kind));
            let shown = card(ui, &title, hidden, false, |ui| {
                if let Some(a) = self.block_controls(ui, i, b) {
                    action = Some(a);
                }
            });
            // Chosen on the page: its card scrolled into view.
            if std::mem::take(&mut self.report_page.reveal)
                && let Some(r) = shown
            {
                r.header_response.scroll_to_me(None);
            }
        }
        card(ui, "Layout", hidden, false, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Reset").on_hover_text("The default layout (the one chosen with Make default, else the built-in one)").clicked() {
                    action = Some(Action::Reset);
                }
                if ui
                    .button("Make default")
                    .on_hover_text(Self::hint("report.setDefault", "Use this layout for every file without one of its own"))
                    .clicked()
                {
                    action = Some(Action::Default(true));
                }
                if self.session.has_default_report()
                    && ui.button("Built-in default").on_hover_text("Files without a layout of their own get the built-in one again").clicked()
                {
                    action = Some(Action::Default(false));
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui.button("Use template…").on_hover_text(Self::hint("report.loadTemplate", "Lay the page out from a template file")).clicked() {
                    action = Some(Action::LoadTemplate);
                }
                if ui.button("Save template…").on_hover_text(Self::hint("report.saveTemplate", "Save this layout as a template file")).clicked() {
                    action = Some(Action::SaveTemplate);
                }
            });
        });
        card(ui, "Notes on the report", hidden, false, |ui| {
            // Set as typed: nothing waits in the pane to be lost when another file opens.
            let mut notes = self.session.notes().unwrap_or("").to_owned();
            let r = ui.add(
                egui::TextEdit::multiline(&mut notes)
                    .desired_rows(4)
                    .desired_width(ui.available_width())
                    .hint_text("About the image, for its report"),
            );
            if named(r, "Report notes").on_hover_text("Kept with the analysis").changed() {
                action = Some(Action::Notes(notes));
            }
        });
        action
    }

    /// The Report card: Save, and the paper.
    fn paper_controls(&mut self, ui: &mut egui::Ui, layout: &Layout, action: &mut Option<Action>) {
        let save = egui::Button::new(egui::RichText::new("Save report…").strong()).min_size(vec2(ui.available_width(), 28.0));
        let (px_w, px_h) = layout.pixels();
        let tip = format!("Save the page as a PDF, or as a PNG or JPEG picture ({px_w} × {px_h} pixels at {} dpi)", layout.dpi);
        if ui.add(save).on_hover_text(Self::hint("export.report", &tip)).clicked() {
            *action = Some(Action::Save);
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let r = egui::ComboBox::from_id_salt("report paper").selected_text(paper_label(layout.paper)).width(96.0).show_ui(ui, |ui| {
                for p in [Paper::A4, Paper::Letter] {
                    if ui.selectable_label(layout.paper == p, paper_label(p)).clicked() && p != layout.paper {
                        *action = Some(Action::Paper(p, layout.orientation));
                    }
                }
                // Custom: the size it has now, to be changed below.
                let (w, h) = layout.paper.portrait_mm();
                let custom = matches!(layout.paper, Paper::Custom { .. });
                if ui.selectable_label(custom, "Custom").clicked() && !custom {
                    *action = Some(Action::Paper(Paper::Custom { width: w, height: h }, layout.orientation));
                }
            });
            named(r.response, "Paper");
            if ui
                .button("Fit to blocks")
                .on_hover_text(Self::hint(
                    "report.fitPage",
                    "Shrink the page to its blocks, 5 mm around them (only the thermal image and the colour bar left: a picture of just those)",
                ))
                .clicked()
            {
                *action = Some(Action::Fit);
            }
        });
        if matches!(layout.paper, Paper::Custom { .. }) {
            // As seen (sides swapped landscape); set when let go.
            let (mut w, mut h) = self.report_page.paper_size.unwrap_or_else(|| layout.size_mm());
            let range = report::MIN_PAPER..=report::MAX_PAPER;
            let (rw, rh) = ui
                .horizontal(|ui| {
                    let rw = named(ui.add(egui::DragValue::new(&mut w).range(range.clone()).speed(0.5).max_decimals(1).suffix(" mm")), "Paper width");
                    ui.label("×");
                    let rh = named(ui.add(egui::DragValue::new(&mut h).range(range).speed(0.5).max_decimals(1).suffix(" mm")), "Paper height");
                    (rw, rh)
                })
                .inner;
            if rw.changed() || rh.changed() {
                self.report_page.paper_size = Some((w, h));
            }
            let busy = [&rw, &rh].iter().any(|r| r.dragged() || r.has_focus());
            if !busy
                && let Some((w, h)) = self.report_page.paper_size.take()
                && (w, h) != layout.size_mm()
            {
                let (w, h) = if layout.orientation == Orientation::Landscape { (h, w) } else { (w, h) };
                *action = Some(Action::Paper(Paper::Custom { width: w, height: h }, layout.orientation));
            }
        }
        ui.horizontal(|ui| {
            for (o, label) in [(Orientation::Portrait, "Portrait"), (Orientation::Landscape, "Landscape")] {
                if ui.radio(layout.orientation == o, label).on_hover_text(Self::hint("report.paper", "Report paper")).clicked()
                    && o != layout.orientation
                {
                    *action = Some(Action::Paper(layout.paper, o));
                }
            }
        });
        ui.horizontal(|ui| {
            let mut dpi = layout.dpi;
            let r = ui.add(egui::DragValue::new(&mut dpi).range(report::MIN_DPI..=report::MAX_DPI).speed(1.0).suffix(" dpi"));
            if named(r, "Resolution").on_hover_text(Self::hint("report.dpi", "The saved picture's resolution")).changed() {
                *action = Some(Action::Dpi(dpi));
            }
            ui.label("Text size");
            let mut pct = (layout.text_scale * 100.0).round();
            let r = ui.add(egui::DragValue::new(&mut pct).range(25.0..=400.0).speed(1.0).suffix(" %"));
            if named(r, "Page text size").on_hover_text(Self::hint("report.textScale", "Every block's text larger or smaller")).changed() {
                *action = Some(Action::TextScale(None, pct / 100.0));
            }
        });
    }

    /// The chosen block's place and size, and its own options.
    fn block_controls(&mut self, ui: &mut egui::Ui, i: usize, b: &Block) -> Option<Action> {
        let mut action = None;
        // Set as changed (each step of a field dragged), kept on the page as a block dragged on it is.
        let mut at = b.at;
        let mut changed = false;
        egui::Grid::new("report block place").num_columns(4).spacing(vec2(6.0, 4.0)).show(ui, |ui| {
            for (row, labels) in [(0, ["X", "Y"]), (1, ["Width", "Height"])] {
                for (col, label) in labels.into_iter().enumerate() {
                    ui.label(label);
                    if let Some(v) = at.get_mut(row * 2 + col) {
                        changed |= ui.add(egui::DragValue::new(v).range(0.0..=report::MAX_PAPER).speed(0.5).max_decimals(1).suffix(" mm")).changed();
                    }
                }
                ui.end_row();
            }
        });
        if changed && at != b.at {
            action = Some(Action::Place(i, at));
        }
        match b.kind {
            Kind::Title | Kind::Text => {
                // As typed while the field has focus (a text block's may be empty there); else as set.
                let mut text = match &self.report_page.text {
                    Some((at, s)) if *at == i => s.clone(),
                    _ => b.text.clone().unwrap_or_default(),
                };
                let hint = if b.kind == Kind::Title { "The file's name and date" } else { "Text on the page" };
                let r = ui.add(egui::TextEdit::multiline(&mut text).desired_rows(2).desired_width(ui.available_width()).hint_text(hint));
                let r = named(r, if b.kind == Kind::Title { "Title text" } else { "Block text" });
                // Set as typed; a text block only with text (it holds some).
                if r.changed() && !(b.kind == Kind::Text && text.trim().is_empty()) {
                    action = Some(Action::Text(i, text.clone()));
                }
                self.report_page.text = r.has_focus().then_some((i, text));
            }
            Kind::Thermal | Kind::Overlay => {
                let mut on = b.labels;
                if ui.checkbox(&mut on, "Name the measurements").changed() {
                    action = Some(Action::Labels(i, on));
                }
            }
            Kind::Profile | Kind::Histogram => {
                // (A profile: lines and polylines only.) By name, so a template finds it in another file; by place
                // where two have the name (as a camera may give them), which a name could not tell apart.
                let measurements = self.session.doc().map(|d| d.measurements.as_slice()).unwrap_or_default();
                let labels: Vec<String> = measurements.iter().map(planck_thermogram::measure::Measurement::display_label).collect();
                let choices: Vec<(Target, String)> = measurements
                    .iter()
                    .zip(&labels)
                    .enumerate()
                    .filter(|(_, (m, _))| b.kind != Kind::Profile || matches!(m.shape, Shape::Line { .. } | Shape::Polyline { .. }))
                    .map(|(k, (_, l))| {
                        // (Alike as the engine finds names: case ignored, in any script.)
                        if labels.iter().filter(|o| o.to_lowercase() == l.to_lowercase()).count() > 1 {
                            (Target::Index(k), format!("{l} (#{})", k + 1))
                        } else {
                            (Target::Name(l.clone()), l.clone())
                        }
                    })
                    .collect();
                let none = if b.kind == Kind::Profile { "The first line" } else { "The whole image" };
                let shown = match &b.measurement {
                    None => none.to_owned(),
                    Some(t) => choices.iter().find(|(c, _)| c == t).map_or_else(
                        || match t {
                            Target::Name(n) => n.clone(),
                            Target::Index(k) => format!("#{}", k + 1),
                        },
                        |(_, l)| l.clone(),
                    ),
                };
                let r = egui::ComboBox::from_id_salt("report measurement").selected_text(shown).width(ui.available_width()).show_ui(ui, |ui| {
                    if ui.selectable_label(b.measurement.is_none(), none).clicked() {
                        action = Some(Action::Measurement(i, None));
                    }
                    for (target, label) in choices {
                        let on = b.measurement.as_ref() == Some(&target);
                        if ui.selectable_label(on, &label).clicked() {
                            action = Some(Action::Measurement(i, Some(target)));
                        }
                    }
                });
                let what = if b.kind == Kind::Profile { "The profile's measurement" } else { "The histogram's measurement" };
                named(r.response, what);
            }
            _ => {}
        }
        ui.horizontal(|ui| {
            ui.label("Text size");
            let mut pct = (b.text_scale * 100.0).round();
            let r = ui.add(egui::DragValue::new(&mut pct).range(25.0..=400.0).speed(1.0).suffix(" %"));
            if named(r, "Block text size").on_hover_text("This block's text, as a part of the page's").changed() {
                action = Some(Action::TextScale(Some(i), pct / 100.0));
            }
        });
        ui.horizontal(|ui| {
            if ui.button("To front").on_hover_text("Drawn over the blocks it overlaps").clicked() {
                action = Some(Action::Front(i));
            }
            if ui.button("Remove").clicked() {
                action = Some(Action::Remove(i));
            }
        });
        action
    }

    fn report_action(&mut self, a: Action, mut layout: Layout) {
        let page = layout.size_mm();
        match a {
            Action::Notes(text) => {
                self.run("notes.set", &json!({ "text": text }));
            }
            Action::Paper(p, o) => {
                let params = match p {
                    Paper::Custom { width, height } => json!({ "paper": "custom", "width": width, "height": height, "orientation": o.id() }),
                    p => json!({ "paper": p.id(), "orientation": o.id() }),
                };
                self.run("report.paper", &params);
            }
            Action::Fit => {
                self.run("report.fitPage", &json!({}));
            }
            Action::Dpi(dpi) => {
                self.run("report.dpi", &json!({ "dpi": dpi }));
            }
            Action::TextScale(block, scale) => {
                let params = match block {
                    Some(i) => json!({ "scale": scale, "block": i }),
                    None => json!({ "scale": scale }),
                };
                self.run("report.textScale", &params);
            }
            Action::Place(i, at) => {
                if let Some(b) = layout.blocks.get_mut(i) {
                    b.at = at;
                    self.set_layout(&layout);
                }
            }
            Action::Text(i, text) => {
                if let Some(b) = layout.blocks.get_mut(i) {
                    b.text = (!text.is_empty()).then_some(text);
                    self.set_layout(&layout);
                }
            }
            Action::Labels(i, on) => {
                if let Some(b) = layout.blocks.get_mut(i) {
                    b.labels = on;
                    self.set_layout(&layout);
                }
            }
            Action::Measurement(i, target) => {
                if let Some(b) = layout.blocks.get_mut(i) {
                    b.measurement = target;
                    self.set_layout(&layout);
                }
            }
            Action::Add(_) | Action::AddAt(..) | Action::AddRect(..) => {
                let (k, b) = match a {
                    Action::AddAt(k, at) => (k, new_block_at(k, page, at)),
                    Action::AddRect(k, at) => {
                        let mut b = new_block(k, page);
                        b.at = at;
                        (k, b)
                    }
                    Action::Add(k) => (k, new_block(k, page)),
                    _ => return,
                };
                layout.blocks.push(b);
                if self.run("report.set", &json!({ "layout": layout.to_json() })) {
                    // The pane's slot for its group shows it now (while that group's tool is chosen, once it isn't).
                    if let Some(g) = BLOCK_GROUPS.iter().position(|g| g.contains(&k))
                        && let Some(slot) = self.slots.blocks.get_mut(g)
                    {
                        *slot = k;
                    }
                    self.report_page.selected = Some(layout.blocks.len() - 1);
                    self.report_page.reveal = true;
                }
            }
            Action::Front(i) => {
                if i < layout.blocks.len() {
                    let b = layout.blocks.remove(i);
                    layout.blocks.push(b);
                    if self.run("report.set", &json!({ "layout": layout.to_json() })) {
                        self.report_page.selected = Some(layout.blocks.len() - 1);
                    }
                }
            }
            Action::Remove(i) => {
                if i < layout.blocks.len() {
                    layout.blocks.remove(i);
                    if self.run("report.set", &json!({ "layout": layout.to_json() })) {
                        self.report_page.selected = None;
                    }
                }
            }
            Action::Reset => {
                self.report_page.selected = None;
                self.run("report.set", &json!({ "layout": Value::Null }));
            }
            Action::Default(on) => {
                // Back to the built-in default: a file without a layout of its own shows another page.
                if !on {
                    self.report_page.selected = None;
                }
                self.run("report.setDefault", &json!({ "on": on }));
            }
            Action::LoadTemplate => {
                self.report_page.selected = None;
                self.load_template_dialog();
            }
            Action::SaveTemplate => self.save_template_dialog(),
            Action::Save => self.export_dialog(Export::Report),
        }
        // Another layout, another block count: a text typed into a block goes with the field's focus.
        self.report_page.text = self.report_page.text.take().filter(|(i, _)| self.report_page.selected == Some(*i));
    }

    /// Asks for a template and lays the page out from it: a file dialog (`report.loadTemplate`), or in a browser
    /// the page's picker ([`App::take_template_request`], then [`App::load_report_template`]).
    fn load_template_dialog(&mut self) {
        if self.browser {
            self.report_page.template_requested = true;
            self.report_page.template_for = Some(self.report_shown());
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            self.load_template_native();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn load_template_native(&mut self) {
        let mut dialog = rfd::FileDialog::new().add_filter("planck report template", &["json", "JSON"]);
        if let Some(dir) = self.session.doc().and_then(|d| d.path.parent()) {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.pick_file() {
            self.run_on_path("report.loadTemplate", &path, json!({}));
        }
    }

    /// Saves the layout as a template: where the system's dialog says (`report.saveTemplate`), or in a browser as
    /// a download.
    fn save_template_dialog(&mut self) {
        if self.browser {
            match self.session.report_template_download() {
                Ok((name, bytes)) => {
                    self.session.status = format!("Downloading {name}");
                    self.downloads.push(super::Download { name, bytes });
                }
                Err(e) => self.session.status = format!("error: {e}"),
            }
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            self.save_template_native();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn save_template_native(&mut self) {
        let Some(doc) = self.session.doc() else { return };
        let stem = doc.path.file_stem().and_then(|s| s.to_str()).unwrap_or("report").to_owned();
        let mut dialog = rfd::FileDialog::new()
            .add_filter("planck report template", &["json"])
            .set_file_name(format!("{stem}{}", planck_engine::report::TEMPLATE_SUFFIX));
        if let Some(dir) = doc.path.parent() {
            dialog = dialog.set_directory(dir);
        }
        // A name not ending in .planck-report.json, or a file that isn't a template, is refused by the command.
        if let Some(path) = dialog.save_file() {
            self.run_on_path("report.saveTemplate", &path, json!({}));
        }
    }

    /// In a browser: a report template was asked for since the last call (the page then shows its file picker).
    pub fn take_template_request(&mut self) -> bool {
        std::mem::take(&mut self.report_page.template_requested)
    }

    /// In a browser: lays the page out from the template the page's picker read, as `report.loadTemplate` does
    /// from a file.
    pub fn load_report_template(&mut self, name: &str, bytes: &[u8]) {
        // Asked for another file than the one shown now (another opened while the page read it).
        if self.report_page.template_for.take() != Some(self.report_shown()) {
            self.session.status = format!("error: {name} was picked before another file or analysis replaced the one shown; use it again");
            return;
        }
        self.session.status = match self.session.load_report_template_bytes(name, bytes) {
            Ok(msg) => msg,
            Err(e) => format!("error: {e}"),
        };
        self.follow_session();
    }
}

/// What a control of the window asked for.
enum Action {
    Notes(String),
    /// A title's or text's text.
    Text(usize, String),
    Paper(Paper, Orientation),
    /// The page fitted to its blocks.
    Fit,
    Dpi(u32),
    /// The page's (`None`) or a block's text size.
    TextScale(Option<usize>, f32),
    /// A block to `[x, y, w, h]`.
    Place(usize, [f32; 4]),
    Labels(usize, bool),
    Measurement(usize, Option<Target>),
    Add(Kind),
    /// A block of the kind at its usual size with its top left corner at `[x, y]` millimetres (clicked on the page).
    AddAt(Kind, [f32; 2]),
    /// A block of the kind at `[x, y, w, h]` millimetres (drawn on the page).
    AddRect(Kind, [f32; 4]),
    Front(usize),
    Remove(usize),
    Reset,
    Default(bool),
    LoadTemplate,
    SaveTemplate,
    Save,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_moved_by_the_keys_moves_exactly_and_stays_on_the_page() {
        let page = (210.0, 297.0);
        assert_eq!(nudged([10.1, 20.1, 30.0, 40.0], vec2(1.0, 0.0), page), [11.1, 20.1, 30.0, 40.0]);
        assert_eq!(nudged([10.1, 20.1, 30.0, 40.0], vec2(0.0, -10.0), page), [10.1, 10.1, 30.0, 40.0]);
        assert_eq!(nudged([175.0, 0.5, 30.0, 40.0], vec2(10.0, -10.0), page), [180.0, 0.0, 30.0, 40.0]);
        // Never -0; a block partly off the page isn't pulled across by a key moving it the other way.
        assert!(nudged([0.998, 5.0, 30.0, 40.0], vec2(-1.0, 0.0), page)[0].is_sign_positive());
        assert_eq!(nudged([200.0, 5.0, 30.0, 40.0], vec2(0.0, 1.0), page), [200.0, 6.0, 30.0, 40.0]);
    }

    #[test]
    fn a_dragged_block_stays_on_the_page_and_snaps() {
        let page = (210.0, 297.0);
        assert_eq!(dragged([10.0, 10.0, 50.0, 40.0], vec2(3.3, -2.2), false, page), [13.5, 8.0, 50.0, 40.0]);
        // Past the edges: against them.
        assert_eq!(dragged([10.0, 10.0, 50.0, 40.0], vec2(-50.0, 500.0), false, page), [0.0, 257.0, 50.0, 40.0]);
        // Resized: no smaller than 5 mm, no further than the page.
        assert_eq!(dragged([10.0, 10.0, 50.0, 40.0], vec2(-100.0, 500.0), true, page), [10.0, 10.0, 5.0, 287.0]);
    }

    #[test]
    fn a_new_block_fits_even_a_small_page() {
        for page in [(25.0, 25.0), (10.0, 10.0), (12.0, 200.0)] {
            for kind in Kind::ALL {
                let [x, y, w, h] = new_block(kind, page).at;
                assert!(w > 0.0 && h > 0.0 && x >= 0.0 && y >= 0.0 && x + w <= page.0 + 0.05 && y + h <= page.1 + 0.05, "{kind:?} {page:?}");
            }
        }
    }

    #[test]
    fn a_new_block_fits_the_page() {
        for page in [(210.0, 297.0), (279.4, 215.9)] {
            for k in Kind::ALL {
                let [x, y, w, h] = new_block(k, page).at;
                assert!(x >= 0.0 && y >= 0.0 && x + w <= page.0 && y + h <= page.1, "{k:?} {page:?}");
            }
        }
    }
}
