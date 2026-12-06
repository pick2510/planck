//! The colour scale on the inspector's Image card: the range's high and low as fields, "Fit to image", and the
//! colour bar between them. Dragging the bar's ends moves that bound, dragging its middle moves both, and a
//! double-click fits the range to the image again. The same commands as the ribbon's Range group (`range.set`,
//! `range.fit`) do it, and the fields behave as the ribbon's do.
//!
//! A range may be reversed (low above high, which reverses the palette): the bar's left end is still the low
//! bound, and dragging keeps the order.

use eframe::egui::{self, Color32, CursorIcon, Rect, Sense, Stroke, pos2, vec2};
use planck_thermogram::Unit;
use planck_thermogram::palette::Lut;

use super::named;
use crate::theme;

/// What was changed on the colour scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Change {
    /// The range, °C (low, high; reversed if it was): `range.set`.
    Set(f32, f32),
    /// `range.fit`.
    Fit,
}

/// Which part of the bar a drag holds.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    Low,
    High,
    Both,
}

/// A drag of the bar: the part held, where the button went down, the range then, and the file it is for.
#[derive(Debug, Clone, Copy)]
struct Drag {
    part: Part,
    x: f32,
    lo: f32,
    hi: f32,
    generation: u64,
}

/// How close to an end of the bar (points) a drag moves that end.
const END: f32 = 10.0;
/// The narrowest range a drag of an end leaves: a share of the range when the drag started, and at least this
/// many °C.
const NARROWEST_SHARE: f32 = 0.01;
const NARROWEST: f32 = 0.1;
/// Space left and right of the bar and the button (points): the pane's scrollbar lies over its right edge.
const INSET_LEFT: f32 = 6.0;
const INSET_RIGHT: f32 = 16.0;
/// The bar's height, and how far its end handles reach above and below it (points).
const BAR: f32 = 18.0;
const HANDLE: f32 = 4.0;

/// Draws the colour scale for `range` (°C) on `lut`; returns what was changed. `generation` is the open file's
/// (a drag is not taken on to another file).
pub(super) fn show(ui: &mut egui::Ui, lut: &Lut, range: (f32, f32), auto: bool, unit: Unit, generation: u64) -> Option<Change> {
    let mut change = None;
    let (lo, hi) = range;
    // As the ribbon's fields: a bound as typed (past the other one reverses the palette), but never an empty range
    // (one dragged onto the other; the drag goes on past it).
    let set = |a: f32, b: f32| ((b - a).abs() > f32::EPSILON).then_some(Change::Set(a, b));
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if let Some(v) = bound(ui, "High", hi, unit) {
            change = set(lo, v);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(INSET_RIGHT);
            let r = ui.add(egui::Button::new("Fit to image").selected(auto)).on_hover_text("Fit the range to the image's coldest and hottest pixel");
            // Its own name: the ribbon's Range group has a "Fit to image" too.
            let r = named(r, "Colour scale fit to image");
            if r.clicked() {
                // Off again: the range stays where it is.
                change = Some(if auto { Change::Set(lo, hi) } else { Change::Fit });
            }
        });
    });
    if let Some(c) = bar(ui, lut, range, generation) {
        change = Some(c);
    }
    ui.horizontal(|ui| {
        if let Some(v) = bound(ui, "Low", lo, unit) {
            change = set(v, hi);
        }
    });
    change
}

/// A bound as a field in the unit shown; the new value in °C when it was changed.
fn bound(ui: &mut egui::Ui, name: &str, celsius: f32, unit: Unit) -> Option<f32> {
    ui.add_sized(vec2(34.0, 20.0), egui::Label::new(name));
    let mut v = unit.from_celsius(celsius);
    let r = ui.add(egui::DragValue::new(&mut v).speed(0.1).fixed_decimals(1).suffix(format!(" {}", unit.symbol())));
    named(r, &format!("Colour scale {}", name.to_lowercase())).changed().then(|| unit.to_celsius(v))
}

/// The colour bar; dragging and double-clicking it change the range.
fn bar(ui: &mut egui::Ui, lut: &Lut, (lo, hi): (f32, f32), generation: u64) -> Option<Change> {
    let t = theme::tokens(ui.ctx());
    ui.add_space(2.0);
    let width = (ui.available_width() - INSET_LEFT - INSET_RIGHT).max(40.0);
    // The handles are part of what can be grabbed. (The keyboard has the fields; the bar still takes focus, so a
    // screen reader finds it and its hover text.)
    let (area, r) = ui
        .horizontal(|ui| {
            ui.add_space(INSET_LEFT);
            ui.allocate_exact_size(vec2(width, BAR + 2.0 * HANDLE), Sense::click_and_drag())
        })
        .inner;
    let r = named(r, "Colour bar");
    let rect = area.shrink2(vec2(0.0, HANDLE));
    let steps = 128usize;
    for i in 0..steps {
        let (t0, t1) = (i as f32 / steps as f32, (i + 1) as f32 / steps as f32);
        let [cr, cg, cb] = lut.get(i * 256 / steps).copied().unwrap_or([0, 0, 0]);
        let seg = Rect::from_min_max(pos2(rect.left() + rect.width() * t0, rect.top()), pos2(rect.left() + rect.width() * t1 + 0.5, rect.bottom()));
        ui.painter().rect_filled(seg, 0.0, Color32::from_rgb(cr, cg, cb));
    }
    // An outline, so a palette's pale end stays visible on a light panel; the ends as handles.
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0, t.border), egui::StrokeKind::Outside);
    for x in [area.left(), area.right()] {
        ui.painter().rect_filled(Rect::from_center_size(pos2(x, area.center().y), vec2(4.0, area.height())), 2.0, t.text);
    }

    let part = |x: f32| {
        if x - area.left() < END {
            Part::Low
        } else if area.right() - x < END {
            Part::High
        } else {
            Part::Both
        }
    };
    let key = r.id.with("drag");
    let held = ui.data(|d| d.get_temp::<Drag>(key)).filter(|d| d.generation == generation);
    // The cursor shows what is held, else what would be.
    let shown = match (r.dragged(), held) {
        (true, Some(d)) => Some(d.part),
        _ => r.hover_pos().map(|p| part(p.x)),
    };
    if let Some(p) = shown {
        ui.ctx().set_cursor_icon(match p {
            Part::Both if r.dragged() => CursorIcon::Grabbing,
            Part::Both => CursorIcon::Grab,
            _ => CursorIcon::ResizeHorizontal,
        });
    }
    let r = r.on_hover_text("Drag an end to move that bound, the middle to move both; double-click to fit to the image");
    if r.double_clicked() {
        return Some(Change::Fit);
    }
    // Where the button went down: a drag starts only once the pointer has moved some way from there.
    if r.drag_started()
        && let Some(p) = ui.input(|i| i.pointer.press_origin())
    {
        ui.data_mut(|d| d.insert_temp(key, Drag { part: part(p.x), x: p.x, lo, hi, generation }));
    }
    let stopped = r.drag_stopped();
    if !r.dragged() && !stopped {
        return None;
    }
    // Another file opened during the drag: it ends there. Released: the last move (maybe in the same frame) still
    // counts, then the drag is done.
    let d = ui.data(|d| d.get_temp::<Drag>(key)).filter(|d| d.generation == generation);
    if stopped {
        ui.data_mut(|d| d.remove::<Drag>(key));
    }
    let d = d?;
    // The pointer where it is; after leaving the window and coming back with the button still held, egui has no
    // interaction position any more, so the latest one.
    let x = r.interact_pointer_pos().or_else(|| ui.input(|i| i.pointer.latest_pos()))?.x;
    dragged(d, (x - d.x) / rect.width()).filter(|&(a, b)| (a, b) != (lo, hi)).map(|(a, b)| Change::Set(a, b))
}

/// The range after a drag by `share` of the bar's width; `None` if it is no range (not finite).
fn dragged(d: Drag, share: f32) -> Option<(f32, f32)> {
    let span = d.hi - d.lo;
    let delta = share * span;
    // The order stays (a reversed range stays reversed) and an end stops short of the other.
    let dir = span.signum();
    let gap = (span.abs() * NARROWEST_SHARE).max(NARROWEST);
    let (a, b) = match d.part {
        Part::Low => {
            let a = d.lo + delta;
            (if (d.hi - a) * dir < gap { d.hi - dir * gap } else { a }, d.hi)
        }
        Part::High => {
            let b = d.hi + delta;
            (d.lo, if (b - d.lo) * dir < gap { d.lo + dir * gap } else { b })
        }
        Part::Both => (d.lo + delta, d.hi + delta),
    };
    (a.is_finite() && b.is_finite() && (b - a).abs() > f32::EPSILON).then_some((a, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drag(part: Part, lo: f32, hi: f32) -> Drag {
        Drag { part, x: 0.0, lo, hi, generation: 0 }
    }

    /// The range after the drag, within float rounding of `want`.
    fn gives(d: Drag, share: f32, want: (f32, f32)) {
        let got = dragged(d, share);
        assert!(got.is_some_and(|(a, b)| (a - want.0).abs() < 1e-4 && (b - want.1).abs() < 1e-4), "{got:?} not {want:?}");
    }

    #[test]
    fn an_end_stops_short_of_the_other_also_for_a_reversed_or_narrow_range() {
        // A quarter of the bar is a quarter of the range.
        gives(drag(Part::High, 0.0, 40.0), -0.25, (0.0, 30.0));
        gives(drag(Part::Low, 0.0, 40.0), 2.0, (39.6, 40.0));
        gives(drag(Part::High, 0.0, 40.0), -2.0, (0.0, 0.4));
        // A narrow range stops at 0.1 °C, not a share of itself, however often it is dragged.
        gives(drag(Part::High, 10.0, 10.5), -2.0, (10.0, 10.1));
        // Reversed: the bar's left end is still the low bound, the order stays.
        gives(drag(Part::High, 40.0, 0.0), 0.25, (40.0, -10.0));
        gives(drag(Part::Low, 40.0, 0.0), 2.0, (0.4, 0.0));
        gives(drag(Part::Both, 40.0, 0.0), 0.5, (20.0, -20.0));
        // No range.
        assert_eq!(dragged(drag(Part::Both, f32::MIN, f32::MAX), 0.5), None);
        assert_eq!(dragged(drag(Part::Both, f32::NAN, 1.0), 0.5), None);
    }
}
