//! The tool pane on the left: the tools that clicks and drags on the picture use (Select, Hand, Zoom and the
//! measurement tools, each staying chosen until another is, or Esc). One-click actions stay in the ribbon. While the
//! Report tab shows, the report's blocks instead ([`App::block_pane`]).

use eframe::egui::{self, Stroke, vec2};
use serde_json::json;

use planck_engine::report::Kind;

use super::App;
use super::profile::PathKind;
use super::report_page::BLOCK_GROUPS;
use crate::cursors::Cursor;
use crate::icons::Icon;
use crate::theme;
use crate::widgets::{self, Look};

/// What clicks and drags on the picture do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    /// A click selects a measurement, a drag moves or resizes it, or pans the picture elsewhere.
    Select,
    /// A drag pans the picture, also over a measurement.
    Hand,
    /// A click zooms in about it (Alt: out), a drag zooms to the rectangle dragged.
    Zoom,
    Spot,
    Box,
    Ellipse,
    Polygon,
    Line,
    Polyline,
    /// A click adds the pixels connected to it within the tolerance, as a polygon.
    Wand,
}

impl Tool {
    pub const ALL: [Tool; 10] =
        [Tool::Select, Tool::Hand, Tool::Zoom, Tool::Spot, Tool::Box, Tool::Ellipse, Tool::Polygon, Tool::Line, Tool::Polyline, Tool::Wand];

    /// Its name in `ui.tool`.
    pub fn id(self) -> &'static str {
        match self {
            Tool::Select => "select",
            Tool::Hand => "hand",
            Tool::Zoom => "zoom",
            Tool::Spot => "spot",
            Tool::Box => "box",
            Tool::Ellipse => "ellipse",
            Tool::Polygon => "polygon",
            Tool::Line => "line",
            Tool::Polyline => "polyline",
            Tool::Wand => "wand",
        }
    }

    pub fn parse(s: &str) -> Option<Tool> {
        Tool::ALL.into_iter().find(|t| t.id() == s)
    }

    /// Its name on the button, and for a screen reader (with " tool").
    pub fn label(self) -> &'static str {
        match self {
            Tool::Select => "Select",
            Tool::Hand => "Hand",
            Tool::Zoom => "Zoom",
            Tool::Spot => "Spot",
            Tool::Box => "Box",
            Tool::Ellipse => "Ellipse",
            Tool::Polygon => "Polygon",
            Tool::Line => "Line",
            Tool::Polyline => "Polyline",
            Tool::Wand => "Magic wand",
        }
    }

    /// Its key (pressed alone, with nothing typed).
    pub fn key(self) -> egui::Key {
        match self {
            Tool::Select => egui::Key::A,
            Tool::Hand => egui::Key::H,
            Tool::Zoom => egui::Key::Z,
            Tool::Spot => egui::Key::S,
            Tool::Box => egui::Key::B,
            Tool::Ellipse => egui::Key::E,
            Tool::Polygon => egui::Key::G,
            Tool::Line => egui::Key::L,
            Tool::Polyline => egui::Key::P,
            Tool::Wand => egui::Key::W,
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Tool::Select => Icon::Select,
            Tool::Hand => Icon::Hand,
            Tool::Zoom => Icon::Zoom,
            Tool::Spot => Icon::Spot,
            Tool::Box => Icon::Box,
            Tool::Ellipse => Icon::Ellipse,
            Tool::Polygon => Icon::Polygon,
            Tool::Line => Icon::Line,
            Tool::Polyline => Icon::Polyline,
            Tool::Wand => Icon::Wand,
        }
    }

    /// What it does, on hover.
    pub fn hint(self) -> &'static str {
        match self {
            Tool::Select => "Select: click a measurement to select it, drag it to move it or its corner to resize it; drag elsewhere to pan",
            Tool::Hand => "Hand: drag to pan the picture, also over a measurement (or hold Space with any tool)",
            Tool::Zoom => "Zoom: click to zoom in, Alt+click to zoom out, drag a rectangle to zoom to it",
            Tool::Spot => "Spot: click where it goes",
            Tool::Box => "Box: drag from one corner to the other",
            Tool::Ellipse => "Ellipse: drag the box around it",
            Tool::Polygon => "Polygon: click its corners; the first again, a double-click or Enter closes it",
            Tool::Line => "Line: click its start and its end",
            Tool::Polyline => "Polyline: click its points; a double-click or Enter ends it",
            Tool::Wand => "Magic wand: click a pixel; those connected to it within the tolerance are added as a polygon",
        }
    }

    /// The line, polyline or polygon it draws by clicks.
    pub fn path(self) -> Option<PathKind> {
        match self {
            Tool::Line => Some(PathKind::Line),
            Tool::Polyline => Some(PathKind::Polyline),
            Tool::Polygon => Some(PathKind::Polygon),
            _ => None,
        }
    }

    /// It adds measurements (needs the thermal image shown).
    pub fn measures(self) -> bool {
        !matches!(self, Tool::Select | Tool::Hand | Tool::Zoom)
    }

    /// Its cursor over the picture, drawn by planck; `None`: the system's.
    pub fn cursor(self, alt: bool) -> Option<Cursor> {
        Some(match self {
            Tool::Select | Tool::Hand => return None,
            Tool::Zoom if alt => Cursor::ZoomOut,
            Tool::Zoom => Cursor::ZoomIn,
            Tool::Spot => Cursor::Spot,
            Tool::Box => Cursor::Box,
            Tool::Ellipse => Cursor::Ellipse,
            Tool::Polygon => Cursor::Polygon,
            Tool::Line => Cursor::Line,
            Tool::Polyline => Cursor::Polyline,
            Tool::Wand => Cursor::Wand,
        })
    }
}

/// The pane's width.
pub(super) const PANE_WIDTH: f32 = 40.0;

/// The tools as the pane groups them: one slot each, showing the one last chosen of its group; the others are in
/// its flyout (as an image editor's tool bar). After the third, a rule: the measurement tools.
pub(super) const TOOL_GROUPS: [&[Tool]; 7] = [
    &[Tool::Select],
    &[Tool::Hand],
    &[Tool::Zoom],
    &[Tool::Spot],
    &[Tool::Box, Tool::Ellipse, Tool::Polygon],
    &[Tool::Line, Tool::Polyline],
    &[Tool::Wand],
];

/// What each slot shows: the tool last chosen of its group.
#[derive(Debug, Clone)]
pub(super) struct Slots {
    pub tools: [Tool; TOOL_GROUPS.len()],
    /// On the Report tab: the block kind each group's slot shows.
    pub blocks: [Kind; BLOCK_GROUPS.len()],
}

impl Default for Slots {
    fn default() -> Self {
        Slots {
            tools: TOOL_GROUPS.map(|g| g.first().copied().unwrap_or(Tool::Select)),
            blocks: BLOCK_GROUPS.map(|g| g.first().copied().unwrap_or(Kind::Title)),
        }
    }
}

/// A slot: the icon button, with a corner mark when its group holds more.
pub(super) struct Slot {
    pub response: egui::Response,
    /// Its flyout is asked for: a right click, a click on the mark, or the button held.
    pub open: bool,
    /// Its tool or block is: a click elsewhere on it, not let go after a hold.
    pub choose: bool,
    /// It is being carried away (a report block, onto the page): pressed and moved, not held for its flyout first.
    pub carried: bool,
}

/// How far the pointer moves before a pressed slot is carried away, points.
const CARRY: f32 = 6.0;

/// The pointer, pressed, has moved more than [`CARRY`] from where it was pressed (more than a click's wobble).
pub(super) fn moved(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.pointer.press_origin().zip(i.pointer.latest_pos()).is_some_and(|(a, b)| a.distance(b) > CARRY))
}

/// A slot. `drag`: it can be carried too (a report block, onto the page).
pub(super) fn slot(ui: &mut egui::Ui, look: Look<'_>, grouped: bool, drag: bool) -> Slot {
    let t = theme::tokens(ui.ctx());
    let enabled = look.disabled.is_none();
    let r = widgets::icon_button(ui, look);
    let r = if drag && enabled { r.interact(egui::Sense::click_and_drag()) } else { r };
    // A press held for the flyout isn't also a click on the slot when let go, nor carried away; one carried away
    // stays so until let go (brought back, it doesn't open the flyout).
    let id = r.id.with("held");
    let carry_id = r.id.with("carried");
    let was_held = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    // (Moved, not only held: egui counts a press held long enough as a drag.)
    let moved = moved(ui.ctx());
    let carried = drag && r.dragged() && (ui.data(|d| d.get_temp::<bool>(carry_id)).unwrap_or(false) || (moved && !was_held));
    if carried {
        ui.data_mut(|d| d.insert_temp(carry_id, true));
    } else {
        ui.data_mut(|d| d.remove::<bool>(carry_id));
    }
    if !grouped {
        let clicked = r.clicked();
        return Slot { response: r, open: false, choose: clicked, carried };
    }
    let c = r.rect.right_bottom() - vec2(3.0, 3.0);
    let mark = vec![c, c - vec2(5.0, 0.0), c - vec2(0.0, 5.0)];
    ui.painter().add(egui::Shape::convex_polygon(mark, t.muted, Stroke::NONE));
    let corner = egui::Rect::from_min_max(r.rect.right_bottom() - vec2(11.0, 11.0), r.rect.right_bottom());
    let on_mark = r.clicked() && r.interact_pointer_pos().is_some_and(|p| corner.contains(p));
    // Carried away: no flyout.
    if carried {
        egui::Popup::close_id(ui.ctx(), egui::Popup::default_response_id(&r));
    }
    // Held still a moment.
    let held = !carried && r.is_pointer_button_down_on() && !moved && ui.input(|i| i.pointer.press_start_time().is_some_and(|t0| i.time - t0 > HOLD));
    if r.is_pointer_button_down_on() {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(HOLD));
    }
    if held {
        ui.data_mut(|d| d.insert_temp(id, true));
    }
    let was_held = r.clicked() && ui.data_mut(|d| d.remove_temp::<bool>(id)).unwrap_or(false);
    if !r.is_pointer_button_down_on() && !r.clicked() {
        ui.data_mut(|d| d.remove::<bool>(id));
    }
    let open = r.secondary_clicked() || on_mark || held;
    let choose = r.clicked() && !on_mark && !was_held;
    Slot { response: r, open, choose, carried }
}

/// How long a slot is held for its flyout, seconds.
const HOLD: f64 = 0.4;

/// A row of a flyout: the icon, the name, the key at the right; marked when it is the one the slot shows.
pub(super) fn row(ui: &mut egui::Ui, icon: Icon, label: &str, key: Option<&str>, chosen: bool, disabled: Option<&str>) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    let enabled = disabled.is_none();
    let (rect, r) = ui.allocate_exact_size(vec2(170.0, 26.0), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    if enabled && r.hovered() {
        ui.painter().rect_filled(rect, 4.0, t.field);
    }
    let color = if enabled { t.text } else { t.muted };
    if chosen {
        ui.painter().circle_filled(egui::pos2(rect.left() + 7.0, rect.center().y), 2.5, t.accent);
    }
    let theme = if ui.visuals().dark_mode { egui::Theme::Dark } else { egui::Theme::Light };
    let colors = crate::icons::IconColors::of(theme);
    let colors = if enabled { colors } else { colors.disabled() };
    crate::icons::paint(ui.painter(), egui::Rect::from_center_size(egui::pos2(rect.left() + 24.0, rect.center().y), vec2(18.0, 18.0)), icon, colors);
    let font = egui::FontId::proportional(13.0);
    ui.painter().text(egui::pos2(rect.left() + 40.0, rect.center().y), egui::Align2::LEFT_CENTER, label, font.clone(), color);
    if let Some(k) = key {
        ui.painter().text(egui::pos2(rect.right() - 8.0, rect.center().y), egui::Align2::RIGHT_CENTER, k, font, t.muted);
    }
    let name = label.to_owned();
    r.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::MenuItemRadio, enabled, chosen, &name));
    match disabled {
        Some(why) => r.on_hover_text(why),
        None => r,
    }
}

/// The flyout of a slot's group, beside it, open while asked.
pub(super) fn flyout<R>(r: &egui::Response, open: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    egui::Popup::from_response(r)
        .open_memory(open.then_some(egui::SetOpenCommand::Bool(true)))
        .kind(egui::PopupKind::Menu)
        .align(egui::RectAlign::RIGHT_START)
        .gap(4.0)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
        .show(|ui| add(ui))
        .map(|r| r.inner)
}

impl App {
    /// Chooses the tool: a shape half drawn is let go of; a line, polyline or polygon tool starts drawing afresh.
    /// Says on the status bar how to use it.
    /// (The tool already chosen: nothing changes, a shape half drawn stays.)
    pub(super) fn set_tool(&mut self, tool: Tool) {
        if tool == self.tool {
            return;
        }
        self.tool = tool;
        if let Some(k) = TOOL_GROUPS.iter().position(|g| g.contains(&tool))
            && let Some(slot) = self.slots.tools.get_mut(k)
        {
            *slot = tool;
        }
        self.drawing = tool.path().map(|kind| super::profile::Drawing { kind, points: Vec::new() });
        self.session.status = self.tool_status(tool);
    }

    /// What the status bar says of a tool when it is chosen.
    pub(super) fn tool_status(&self, tool: Tool) -> String {
        match tool {
            Tool::Select => String::new(),
            Tool::Wand => format!(
                "Click on the image: the pixels connected to it within ±{} K are added as a polygon (Esc: the Select tool)",
                self.wand_tolerance
            ),
            t => format!("{} (Esc: the Select tool)", t.hint()),
        }
    }

    /// The magic wand adds a region on a click now: chosen, and no folder search going on (a click would add to
    /// the file still shown while another is looked for).
    pub(super) fn wand_active(&self) -> bool {
        self.tool == Tool::Wand && self.tool_acts()
    }

    /// The chosen tool acts on a click now: not a measurement tool while a folder search looks for another file (a
    /// click would add to the file being left).
    pub(super) fn tool_acts(&self) -> bool {
        !(self.tool.measures() && self.session.searching().is_some())
    }

    /// The tool the pointer has now: the Hand while Space is held (nothing typed), else the chosen one.
    pub(super) fn tool_now(&self, ctx: &egui::Context) -> Tool {
        let space = !self.keyboard_busy && ctx.input(|i| i.key_down(egui::Key::Space));
        if space { Tool::Hand } else { self.tool }
    }

    /// Why a tool can't be chosen now, if it can't: every tool needs a file, a measurement tool the thermal image.
    pub(super) fn tool_reason(&self, tool: Tool) -> Option<&'static str> {
        match tool {
            Tool::Wand => self.reason("ui.wand"),
            t if t.measures() => self.reason("ui.drawLine"),
            _ => self.reason("ui.tool"),
        }
    }

    /// The pane: the tools' slots (each group's others in its flyout).
    pub(super) fn tool_pane(&mut self, ui: &mut egui::Ui) {
        if self.report_page.open {
            self.block_pane(ui);
            return;
        }
        let t = theme::tokens(ui.ctx());
        self.place = "Tools".to_owned();
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let rule = |ui: &mut egui::Ui| {
                let (r, _) = ui.allocate_exact_size(vec2(PANE_WIDTH - 12.0, 7.0), egui::Sense::hover());
                ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, t.border));
            };
            let mut chosen: Option<Tool> = None;
            for (k, group) in TOOL_GROUPS.iter().enumerate() {
                if k == 3 {
                    rule(ui);
                }
                self.record("ui.tool");
                // The chosen tool, if of this group; else the one last chosen of it.
                let shown = if group.contains(&self.tool) { self.tool } else { self.slots.tools.get(k).copied().unwrap_or(self.tool) };
                let name = format!("{} tool", shown.label());
                let more = if group.len() > 1 { " · right-click or hold for the others" } else { "" };
                let hint = format!("{} ({}){more}", shown.hint(), shown.key().name());
                let look = Look { icon: shown.icon(), label: &name, hint, disabled: self.tool_reason(shown), selected: group.contains(&self.tool) };
                let Slot { response: r, open, choose: click, .. } = slot(ui, look, group.len() > 1, false);
                if click {
                    chosen = Some(shown);
                }
                let picked = flyout(&r, open, |ui| {
                    let mut picked = None;
                    for &tool in *group {
                        if row(ui, tool.icon(), tool.label(), Some(tool.key().name()), tool == shown, self.tool_reason(tool)).clicked() {
                            picked = Some(tool);
                        }
                    }
                    picked
                });
                if let Some(tool) = picked.flatten() {
                    chosen = Some(tool);
                }
            }
            if let Some(tool) = chosen {
                self.run_ui("ui.tool", &json!({ "tool": tool.id() }));
            }
        });
    }
}
