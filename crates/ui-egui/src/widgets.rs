//! The ribbon's controls: big buttons (a 32 px icon over the label), small ones (an 18 px icon beside it), icon
//! buttons, tabs and captioned groups. Colours come from the theme's tokens; every control has an accessible
//! role and name, and a disabled one says why on hover.

use eframe::egui::{self, Align2, FontId, Rect, Response, Sense, Stroke, StrokeKind, Theme, Ui, accesskit::Role, pos2, vec2};

use crate::icons::{self, Icon, IconColors};
use crate::theme::{self, Tokens};

/// Height of the row of controls in a group.
pub const GROUP_HEIGHT: f32 = 70.0;
/// A small button's height; three fit a group.
pub const SMALL_HEIGHT: f32 = 22.0;

/// How a control looks and what it says on hover.
pub struct Look<'a> {
    pub icon: Icon,
    pub label: &'a str,
    /// Shown on hover (with the shortcut, if any).
    pub hint: String,
    /// `Some(why)` when it can't be used now.
    pub disabled: Option<&'a str>,
    /// A toggle that is on, or the current choice.
    pub selected: bool,
}

fn icon_colors(ui: &Ui, enabled: bool) -> IconColors {
    let theme = if ui.visuals().dark_mode { Theme::Dark } else { Theme::Light };
    let c = IconColors::of(theme);
    if enabled { c } else { c.disabled() }
}

/// The fill behind a control: hovered, pressed, or chosen.
fn background(ui: &Ui, t: &Tokens, rect: Rect, r: &Response, selected: bool, enabled: bool) {
    let fill = if selected {
        Some(t.accent.gamma_multiply(if r.is_pointer_button_down_on() { 0.32 } else { 0.2 }))
    } else if enabled && r.is_pointer_button_down_on() {
        Some(t.accent.gamma_multiply(0.24))
    } else if enabled && r.hovered() {
        Some(t.field)
    } else {
        None
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, 5.0, fill);
    }
    if selected {
        ui.painter().rect_stroke(rect, 5.0, Stroke::new(1.0, t.accent.gamma_multiply(0.7)), StrokeKind::Inside);
    }
    if r.has_focus() {
        ui.painter().rect_stroke(rect.expand(1.0), 6.0, Stroke::new(1.5, t.accent), StrokeKind::Outside);
    }
}

/// Hover text, and the reason when disabled.
fn hover(r: Response, look: &Look<'_>) -> Response {
    match look.disabled {
        Some(why) => {
            // Screen readers say why too.
            r.ctx.accesskit_node_builder(r.id, |node| node.set_description(why));
            r.on_hover_text(format!("{}\n{why}", look.hint))
        }
        None => r.on_hover_text(&look.hint),
    }
}

fn finish(ui: &Ui, r: &Response, look: &Look<'_>) {
    let enabled = look.disabled.is_none();
    let selected = look.selected;
    let label = look.label.to_owned();
    r.widget_info(|| egui::WidgetInfo::selected(Role::Button, enabled, selected, &label));
    if enabled && r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

/// A big button: the icon over its label (up to two lines).
pub fn big(ui: &mut Ui, look: Look<'_>) -> Response {
    let t = theme::tokens(ui.ctx());
    let font = FontId::proportional(12.0);
    let enabled = look.disabled.is_none();
    let color = if enabled { t.text } else { t.muted.gamma_multiply(0.7) };
    let galley = ui.painter().layout(look.label.to_owned(), font, color, 104.0);
    let width = (galley.size().x + 14.0).max(52.0);
    // Disabled, it can still take the keyboard (Tab), so its reason can be found.
    let sense = if enabled { Sense::click() } else { Sense::FOCUSABLE };
    let (rect, r) = ui.allocate_exact_size(vec2(width, GROUP_HEIGHT), sense);
    background(ui, &t, rect, &r, look.selected, enabled);
    let icon = Rect::from_center_size(egui::pos2(rect.center().x, rect.top() + 20.0), vec2(32.0, 32.0));
    icons::paint(ui.painter(), icon, look.icon, icon_colors(ui, enabled));
    let at = egui::pos2(rect.center().x - galley.size().x / 2.0, rect.top() + 38.0);
    ui.painter().galley(at, galley, color);
    finish(ui, &r, &look);
    hover(r, &look)
}

/// A small button: the icon beside its label, one row.
pub fn small(ui: &mut Ui, look: Look<'_>) -> Response {
    let t = theme::tokens(ui.ctx());
    let enabled = look.disabled.is_none();
    let color = if enabled { t.text } else { t.muted.gamma_multiply(0.7) };
    let galley = ui.painter().layout_no_wrap(look.label.to_owned(), FontId::proportional(12.5), color);
    let width = 6.0 + 18.0 + 6.0 + galley.size().x + 8.0;
    // Disabled, it can still take the keyboard (Tab), so its reason can be found.
    let sense = if enabled { Sense::click() } else { Sense::FOCUSABLE };
    let (rect, r) = ui.allocate_exact_size(vec2(width, SMALL_HEIGHT), sense);
    background(ui, &t, rect, &r, look.selected, enabled);
    let icon = Rect::from_center_size(egui::pos2(rect.left() + 15.0, rect.center().y), vec2(18.0, 18.0));
    icons::paint(ui.painter(), icon, look.icon, icon_colors(ui, enabled));
    ui.painter().galley(egui::pos2(rect.left() + 30.0, rect.center().y - galley.size().y / 2.0), galley, color);
    finish(ui, &r, &look);
    hover(r, &look)
}

/// An icon alone (the header's quick access); the label is its accessible name and tooltip.
pub fn icon_button(ui: &mut Ui, look: Look<'_>) -> Response {
    let t = theme::tokens(ui.ctx());
    let enabled = look.disabled.is_none();
    // Disabled, it can still take the keyboard (Tab), so its reason can be found.
    let sense = if enabled { Sense::click() } else { Sense::FOCUSABLE };
    let (rect, r) = ui.allocate_exact_size(vec2(28.0, 26.0), sense);
    background(ui, &t, rect, &r, look.selected, enabled);
    icons::paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(18.0, 18.0)), look.icon, icon_colors(ui, enabled));
    finish(ui, &r, &look);
    hover(r, &look)
}

/// A tab over the picture that can be closed: [`tab`] with a × at its right (named `close` for a screen reader), and
/// closed by a middle click too. The tab's response, and whether it was closed.
pub fn closable_tab(ui: &mut Ui, label: &str, active: bool, raised: egui::Color32, close: &str) -> (Response, bool) {
    let t = theme::tokens(ui.ctx());
    let r = tab_sized(ui, label, active, raised, 18.0);
    // Over the tab (added after it, so it takes the clicks there).
    let x = Rect::from_center_size(pos2(r.rect.right() - 16.0, r.rect.center().y + 1.0), vec2(16.0, 16.0));
    let xr = ui.interact(x, r.id.with("close"), Sense::click());
    let p = ui.painter();
    if xr.hovered() {
        p.rect_filled(x, 4.0, t.field);
    }
    let colour = if xr.hovered() || active { t.text } else { t.muted };
    let c = x.center();
    let d = 3.5;
    p.line_segment([c + vec2(-d, -d), c + vec2(d, d)], Stroke::new(1.3, colour));
    p.line_segment([c + vec2(-d, d), c + vec2(d, -d)], Stroke::new(1.3, colour));
    let name = close.to_owned();
    xr.widget_info(|| egui::WidgetInfo::labeled(Role::Button, true, &name));
    let closed = xr.clicked() || xr.middle_clicked() || r.middle_clicked();
    xr.on_hover_text(close);
    (r, closed)
}

/// A tab of the ribbon. The active one is raised and marked by a bar above its label.
pub fn tab(ui: &mut Ui, label: &str, active: bool, raised: egui::Color32) -> Response {
    tab_sized(ui, label, active, raised, 0.0)
}

/// [`tab`], `extra` points wider at its right (for a ×), its label kept left of it.
fn tab_sized(ui: &mut Ui, label: &str, active: bool, raised: egui::Color32, extra: f32) -> Response {
    let t = theme::tokens(ui.ctx());
    let font = FontId::proportional(13.0);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, if active { t.text } else { t.muted });
    let (rect, r) = ui.allocate_exact_size(vec2(galley.size().x + 24.0 + extra, 28.0), Sense::click());
    let p = ui.painter();
    if active {
        p.rect_filled(rect, egui::CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 }, raised);
        p.rect_filled(Rect::from_min_size(rect.min + vec2(8.0, 0.0), vec2(rect.width() - 16.0, 3.0)), 1.5, t.accent);
    } else if r.hovered() {
        p.rect_filled(rect.shrink2(vec2(2.0, 3.0)), 5.0, t.field);
    }
    if r.has_focus() {
        p.rect_stroke(rect, 6.0, Stroke::new(1.5, t.accent), StrokeKind::Inside);
    }
    let color = if active || r.hovered() { t.text } else { t.muted };
    p.galley(rect.center() - vec2(extra / 2.0, 0.0) - galley.size() / 2.0 + vec2(0.0, 1.0), galley, color);
    let name = label.to_owned();
    r.widget_info(|| egui::WidgetInfo::selected(Role::Tab, true, active, &name));
    r
}

/// A group of the ribbon: its controls, its caption below, a hairline after it.
pub fn group<R>(ui: &mut Ui, caption: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = theme::tokens(ui.ctx());
    let out = ui
        .vertical(|ui| {
            ui.spacing_mut().item_spacing = vec2(2.0, 1.0);
            let inner = ui
                .allocate_ui_with_layout(vec2(0.0, GROUP_HEIGHT), egui::Layout::left_to_right(egui::Align::Min), |ui| {
                    ui.set_min_height(GROUP_HEIGHT);
                    // Labels in a group take the room they need; the ribbon scrolls when it runs out.
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                    add(ui)
                })
                .inner;
            let width = ui.min_rect().width();
            let (rect, _) = ui.allocate_exact_size(vec2(width.max(40.0), 16.0), Sense::hover());
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, caption, FontId::proportional(11.0), t.muted);
            inner
        })
        .inner;
    let (sep, _) = ui.allocate_exact_size(vec2(9.0, GROUP_HEIGHT + 16.0), Sense::hover());
    ui.painter().vline(sep.center().x, sep.y_range().shrink(6.0), Stroke::new(1.0, t.border));
    out
}

/// Up to three small controls stacked in a column.
pub fn stack<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
        add(ui)
    })
    .inner
}
