//! The colour scale on the inspector's Image card: the range's high and low as fields, "Fit to image", and the
//! colour bar between them. Dragging the bar's ends moves that bound, dragging its middle moves both, and a
//! double-click fits the range to the image again. The same commands as the ribbon's Range group (`range.set`,
//! `range.fit`) do it, and the fields behave as the ribbon's do.
//!
//! Below them, the palette's colours: smooth, or a number of flat bands. Their breaks show as markers under the bar
//! and as fields; a marker drags its break and a right-click removes it. Breaks moved by hand stay where they are
//! when the range changes, until Even breaks spreads them again (`scale.steps`, `scale.breaks`, `scale.even`).
//!
//! Last, transparency: temperatures below or above a threshold get no colour, so the photo shows through in
//! Overlay and the background in Thermal view (`scale.transparent`). The bar shows those parts as a checkerboard.
//!
//! Then the isotherm: temperatures from one threshold to another (or all above one, or all below) shown in one
//! colour, which comes before transparency (`scale.isotherm`). The bar shows the band in that colour.
//!
//! A range may be reversed (low above high, which reverses the palette): the bar's left end is still the low
//! bound, and dragging keeps the order.

use eframe::egui::{self, Color32, CursorIcon, Rect, Sense, Stroke, pos2, vec2};
use planck_thermogram::Unit;
use planck_thermogram::palette::{Isotherm, Lut, MAX_COLOURS, Scale};

use super::named;
use crate::theme;

/// What was changed on the colour scale.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Change {
    /// The range, °C (low, high; reversed if it was): `range.set`.
    Set(f32, f32),
    /// `range.fit`.
    Fit,
    /// `range.climate`.
    FitClimate,
    /// The number of colours, 0 smooth: `scale.steps`.
    Colours(usize),
    /// Breaks placed by hand, °C, ascending: `scale.breaks`.
    Breaks(Vec<f32>),
    /// `scale.even`.
    Even,
    /// Transparent below and above, °C (`None`: off), and whether a field is being dragged: `scale.transparent`.
    Transparent(Option<f32>, Option<f32>, bool),
    /// The isotherm (`None`: off), and whether a field is being dragged: `scale.isotherm`.
    Isotherm(Option<Isotherm>, bool),
}

/// What the colour scale shows.
pub(super) struct Look {
    /// °C, low and high (reversed if low is above).
    pub range: (f32, f32),
    /// The range follows the image.
    pub auto: bool,
    /// Whether the range follows the climate; `None` while it can't (no inside climate and outside air).
    pub climate: Option<bool>,
    /// 0 smooth, else the number of bands.
    pub colours: u8,
    /// Ascending, °C.
    pub breaks: Vec<f32>,
    /// The breaks were placed by hand.
    pub placed: bool,
    /// Transparent below and above, °C.
    pub below: Option<f32>,
    pub above: Option<f32>,
    pub isotherm: Option<Isotherm>,
    /// The critical temperature the surfaces at risk are shown at or below (`None`: not shown): `risk.set`.
    pub risk: Option<f32>,
    /// The alarms' limits (°C), each with its name and rule, marked on the bar where they lie in the range.
    pub limits: Vec<(f32, String)>,
    /// Changes when another file is opened or an analysis replaces what it set (applied, or back to the file's
    /// own): what the isotherm's switches remember is for one such state.
    pub analysis: u64,
}

/// The colours a stepped palette gets when switched on.
const DEFAULT_COLOURS: usize = 8;
/// How close to a marker (points) a press grabs it.
const MARKER: f32 = 7.0;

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
pub(super) fn show(ui: &mut egui::Ui, lut: &Lut, look: &Look, unit: Unit, generation: u64) -> Option<Change> {
    let mut change = None;
    let (range, auto) = (look.range, look.auto);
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
    if let Some(c) = bar(ui, lut, look, generation) {
        change = Some(c);
    }
    ui.horizontal(|ui| {
        if let Some(v) = bound(ui, "Low", lo, unit) {
            change = set(v, hi);
        }
        // Under Fit to image: once the climate gives both air temperatures.
        if let Some(on) = look.climate {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(INSET_RIGHT);
                let r = ui
                    .add(egui::Button::new("Fit to climate").selected(on))
                    .on_hover_text("The range from the outside air (fRsi 0) to the inside air (fRsi 1), following the climate");
                let r = named(r, "Colour scale fit to climate");
                if r.clicked() {
                    change = Some(if on { Change::Set(lo, hi) } else { Change::FitClimate });
                }
            });
        }
    });
    if let Some(c) = colours(ui, look, unit) {
        change = Some(c);
    }
    if let Some(c) = transparent(ui, look, unit) {
        change = Some(c);
    }
    if let Some(c) = isotherm(ui, look, unit) {
        change = Some(c);
    }
    change
}

/// Transparent below and above a temperature, each switched on and off. A threshold switched on again comes back
/// where it was; the first time, a quarter of the range in from that end.
fn transparent(ui: &mut egui::Ui, look: &Look, unit: Unit) -> Option<Change> {
    let mut change = None;
    let (lo, hi) = (look.range.0.min(look.range.1), look.range.0.max(look.range.1));
    let key = egui::Id::unique("planck transparent last");
    let (last_below, last_above) = ui.data(|d| d.get_temp::<(Option<f32>, Option<f32>)>(key)).unwrap_or_default();
    ui.add_space(6.0);
    // One threshold: its switch and field. `other` is the other one's value, which it must stay short of.
    let row = |ui: &mut egui::Ui, name: &str, value: Option<f32>, last: Option<f32>, first: f32, other: Option<f32>, below: bool| {
        let end = if below { lo } else { hi };
        let mut out = None;
        ui.horizontal(|ui| {
            ui.add_space(INSET_LEFT);
            let mut on = value.is_some();
            let hover = if below { "Leave temperatures below this without colour" } else { "Leave temperatures above this without colour" };
            let r = ui.add_sized(vec2(128.0, 20.0), egui::Checkbox::new(&mut on, format!("Transparent {name}"))).on_hover_text(hover);
            let short_of = |v: f32| match other {
                Some(o) if below => v.min(o.next_down()),
                Some(o) => v.max(o.next_up()),
                None => v,
            };
            if named(r, &format!("Transparent {name}")).changed() {
                // Where it was, or a quarter in; past the other threshold, halfway between that and the range's end.
                let v = last.unwrap_or(first);
                let v = match other {
                    Some(o) if (below && v >= o) || (!below && v <= o) => (o + end) / 2.0,
                    _ => v,
                };
                out = Some((on.then(|| short_of(v)), false));
            }
            let mut v = unit.from_celsius(value.or(last).unwrap_or(first));
            let field = egui::DragValue::new(&mut v).speed(0.1).fixed_decimals(1).suffix(format!(" {}", unit.symbol()));
            let r = ui.add_enabled(value.is_some(), field);
            let r = named(r, &format!("Transparent {name} temperature"));
            if r.changed() {
                out = Some((Some(short_of(unit.to_celsius(v))), r.dragged()));
            }
        });
        out
    };
    let span = hi - lo;
    if let Some((b, dragged)) = row(ui, "below", look.below, last_below, lo + span / 4.0, look.above, true) {
        change = Some(Change::Transparent(b, look.above, dragged));
    }
    if let Some((a, dragged)) = row(ui, "above", look.above, last_above, hi - span / 4.0, look.below, false) {
        change = Some(Change::Transparent(look.below, a, dragged));
    }
    // What was on, for switching it on again.
    let keep = (look.below.or(last_below), look.above.or(last_above));
    if keep != (last_below, last_above) {
        ui.data_mut(|d| d.insert_temp(key, keep));
    }
    change
}

/// What the inspector remembers of the open file's isotherm, to switch it or an end on again as it was: each end's
/// last temperature (kept while that end is off), which ends were on, and the colour (one chosen while off too).
/// For one file and analysis only ([`Look::analysis`]): another file, or an analysis applied or reverted, starts
/// afresh, not with a band from what was replaced.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Memory {
    generation: u64,
    from: Option<f32>,
    to: Option<f32>,
    ends: Option<(bool, bool)>,
    colour: Option<[u8; 3]>,
}

/// The isotherm: a band from one temperature to another in one colour. Off, it takes one row: its switch and colour.
/// On, a second row has the band's ends, each switched on and off (one off: open on that side; both off: no
/// isotherm). Switched on again, it comes back as it was for this file; the first time, from 60 % to 80 % of the
/// range shown then.
fn isotherm(ui: &mut egui::Ui, look: &Look, unit: Unit) -> Option<Change> {
    let generation = look.analysis;
    let mut change = None;
    let (lo, hi) = (look.range.0.min(look.range.1), look.range.0.max(look.range.1));
    let key = egui::Id::unique("planck isotherm memory");
    let fresh = Memory { generation, from: None, to: None, ends: None, colour: None };
    let mut memory = ui.data(|d| d.get_temp::<Memory>(key)).filter(|m| m.generation == generation).unwrap_or(fresh);
    // What is on now is remembered as it is.
    if let Some(i) = look.isotherm {
        memory.from = i.from.or(memory.from);
        memory.to = i.to.or(memory.to);
        memory.ends = Some((i.from.is_some(), i.to.is_some()));
        memory.colour = Some(i.colour);
    }
    let span = hi - lo;
    let first = (lo + span * 0.6, lo + span * 0.8);
    let colour = look.isotherm.map(|i| i.colour).or(memory.colour).unwrap_or(Isotherm::COLOUR);
    let (from, to) = (look.isotherm.and_then(|i| i.from), look.isotherm.and_then(|i| i.to));
    // The band as it would be, or none when neither end is on.
    let band = |from: Option<f32>, to: Option<f32>| (from.is_some() || to.is_some()).then_some(Isotherm { from, to, colour });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(INSET_LEFT);
        let mut on = look.isotherm.is_some();
        // Left in a slot as wide as the transparency switches', so the colour lines up with their fields.
        let slot = ui.allocate_ui_with_layout(vec2(128.0, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.checkbox(&mut on, "Isotherm").on_hover_text("Show the temperatures in a band in one colour, even where they would be transparent")
        });
        ui.add_space((128.0 - slot.response.rect.width()).max(0.0));
        let r = slot.inner;
        if named(r, "Isotherm").changed() {
            // As it was for this file, else from 60 % to 80 % of the range shown now.
            let (on_from, on_to) = memory.ends.unwrap_or((true, true));
            let f = on_from.then(|| memory.from.unwrap_or(first.0));
            let t = on_to.then(|| memory.to.unwrap_or(first.1));
            let (f, t) = match (f, t) {
                (Some(f), Some(t)) if f > t => (Some(f), Some(f)),
                ft => ft,
            };
            change = Some(Change::Isotherm(if on { band(f, t) } else { None }, false));
        }
        let mut c = colour;
        let r = named(egui::widgets::color_picker::color_edit_button_srgb(ui, &mut c), "Isotherm colour");
        if r.changed() && c != colour {
            match look.isotherm {
                Some(i) => change = Some(Change::Isotherm(Some(Isotherm { colour: c, ..i }), false)),
                // Off: only the colour is kept, for when it is switched on.
                None => memory.colour = Some(c),
            }
        }
    });
    if look.isotherm.is_some() {
        // Each end: its switch and field, kept on its side of the other (equal is a band of one temperature).
        let end = |ui: &mut egui::Ui, is_from: bool, value: Option<f32>, last: Option<f32>, other: Option<f32>| {
            let name = if is_from { "from" } else { "to" };
            let first = if is_from { first.0 } else { first.1 };
            let keep = |v: f32| match other {
                Some(o) if is_from => v.min(o),
                Some(o) => v.max(o),
                None => v,
            };
            let mut out = None;
            let mut on = value.is_some();
            let hover = if is_from {
                "The band's lowest temperature (off: all below the other end)"
            } else {
                "The band's highest temperature (off: all above the other end)"
            };
            let r = ui.checkbox(&mut on, name).on_hover_text(hover);
            if named(r, &format!("Isotherm {name}")).changed() {
                out = Some((on.then(|| keep(last.unwrap_or(first))), false));
            }
            let mut v = unit.from_celsius(value.or(last).unwrap_or(first));
            let field = egui::DragValue::new(&mut v).speed(0.1).fixed_decimals(1).suffix(format!(" {}", unit.symbol()));
            let r = named(ui.add_enabled(value.is_some(), field), &format!("Isotherm {name} temperature"));
            if r.changed() {
                out = Some((Some(keep(unit.to_celsius(v))), r.dragged()));
            }
            out
        };
        ui.horizontal(|ui| {
            ui.add_space(INSET_LEFT + 18.0);
            if let Some((f, dragged)) = end(ui, true, from, memory.from, to) {
                change = Some(Change::Isotherm(band(f, to), dragged));
            }
            ui.add_space(6.0);
            if let Some((t, dragged)) = end(ui, false, to, memory.to, from) {
                change = Some(Change::Isotherm(band(from, t), dragged));
            }
        });
    }
    if ui.data(|d| d.get_temp::<Memory>(key)) != Some(memory) {
        ui.data_mut(|d| d.insert_temp(key, memory));
    }
    change
}

/// The palette's colours: smooth or stepped, how many, and the breaks.
fn colours(ui: &mut egui::Ui, look: &Look, unit: Unit) -> Option<Change> {
    let mut change = None;
    let n = usize::from(look.colours);
    let t = theme::tokens(ui.ctx());
    ui.add_space(6.0);
    let mut stepped = n > 0;
    let r = ui.checkbox(&mut stepped, "Discrete colours").on_hover_text("Show the palette in flat bands instead of a smooth gradient");
    if r.changed() {
        change = Some(Change::Colours(if stepped { DEFAULT_COLOURS } else { 0 }));
    }
    if n == 0 {
        return change;
    }
    ui.horizontal(|ui| {
        ui.add_sized(vec2(52.0, 20.0), egui::Label::new("Colours"));
        if named(ui.add_enabled(n > 2, egui::Button::new("−").small()), "Fewer colours").clicked() {
            change = Some(Change::Colours(n - 1));
        }
        let mut v = n;
        let r = ui.add(egui::DragValue::new(&mut v).range(2..=MAX_COLOURS).speed(0.1));
        // Its own name: the ribbon has a "Colours" choice too.
        if named(r, "Number of colours").changed() && v != n {
            change = Some(Change::Colours(v));
        }
        if named(ui.add_enabled(n < MAX_COLOURS, egui::Button::new("+").small()), "More colours").clicked() {
            change = Some(Change::Colours(n + 1));
        }
        let breaks = n - 1;
        ui.label(egui::RichText::new(if breaks == 1 { "1 break".to_owned() } else { format!("{breaks} breaks") }).color(t.muted).size(12.0));
    });
    // Each break as a field, kept between its neighbours.
    ui.label(format!("Breaks ({})", unit.symbol()));
    ui.horizontal_wrapped(|ui| {
        ui.add_space(INSET_LEFT);
        for (i, b) in look.breaks.iter().enumerate() {
            let mut v = unit.from_celsius(*b);
            let r = ui.add(egui::DragValue::new(&mut v).speed(0.1).fixed_decimals(1));
            if named(r, &format!("Break {}", i + 1)).changed() {
                let mut breaks = look.breaks.clone();
                if let Some(slot) = breaks.get_mut(i) {
                    *slot = unit.to_celsius(v);
                }
                change = Some(Change::Breaks(between_neighbours(breaks, i)));
            }
        }
    });
    ui.horizontal(|ui| {
        ui.add_space(INSET_LEFT);
        let more = ui
            .add_enabled(n < MAX_COLOURS, egui::Button::new("+ Break"))
            .on_hover_text("One colour more: even breaks spread again; breaks you placed stay, and the widest band is split in two");
        if more.clicked() {
            change = Some(Change::Colours(n + 1));
        }
        let even = ui
            .add_enabled(look.placed, egui::Button::new("Even breaks"))
            .on_hover_text("Spread the breaks evenly over the range")
            .on_disabled_hover_text("The breaks are even: move one, on the bar or in its field, to place it");
        if even.clicked() {
            change = Some(Change::Even);
        }
    });
    change
}

/// The breaks with break `i` kept strictly between its neighbours (as the engine needs them).
fn between_neighbours(mut breaks: Vec<f32>, i: usize) -> Vec<f32> {
    let below = i.checked_sub(1).and_then(|j| breaks.get(j)).copied();
    let above = breaks.get(i + 1).copied();
    if let Some(b) = breaks.get_mut(i) {
        // At least the next number past each neighbour, however close they are.
        if let Some(lo) = below {
            *b = b.max(lo.next_up());
        }
        if let Some(hi) = above {
            *b = b.min(hi.next_down());
        }
    }
    breaks
}

/// A bound as a field in the unit shown; the new value in °C when it was changed.
fn bound(ui: &mut egui::Ui, name: &str, celsius: f32, unit: Unit) -> Option<f32> {
    ui.add_sized(vec2(34.0, 20.0), egui::Label::new(name));
    let mut v = unit.from_celsius(celsius);
    let r = ui.add(egui::DragValue::new(&mut v).speed(0.1).fixed_decimals(1).suffix(format!(" {}", unit.symbol())));
    named(r, &format!("Colour scale {}", name.to_lowercase())).changed().then(|| unit.to_celsius(v))
}

/// The colour bar, and under it a marker for each break; dragging and double-clicking the bar change the range,
/// dragging a marker moves its break and a right-click removes it.
fn bar(ui: &mut egui::Ui, lut: &Lut, look: &Look, generation: u64) -> Option<Change> {
    let (lo, hi) = look.range;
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
    // Each sliver of the bar in the colour of the temperature at its middle; the bands' edges exactly at the
    // breaks.
    let scale = Scale::new(lut, lo, hi, &look.breaks);
    let x_of = |c: f32| rect.left() + rect.width() * ((c - lo) / (hi - lo));
    let mut cuts: Vec<f32> = vec![rect.left(), rect.right()];
    if look.colours > 0 {
        cuts.extend(look.breaks.iter().map(|&b| x_of(b)).filter(|x| x.is_finite() && *x > rect.left() && *x < rect.right()));
    } else {
        let steps = 128u16;
        cuts.extend((1..steps).map(|i| rect.left() + rect.width() * f32::from(i) / f32::from(steps)));
    }
    cuts.sort_by(f32::total_cmp);
    for (x0, x1) in cuts.iter().copied().zip(cuts.iter().copied().skip(1)) {
        let mid = lo + (hi - lo) * (((x0 + x1) / 2.0 - rect.left()) / rect.width());
        let [cr, cg, cb] = scale.color(mid).unwrap_or([0, 0, 0]);
        let seg = Rect::from_min_max(pos2(x0, rect.top()), pos2(x1 + 0.5, rect.bottom()));
        ui.painter().rect_filled(seg, 0.0, Color32::from_rgb(cr, cg, cb));
    }
    // The transparent parts as a checkerboard, behind a line at each threshold.
    let clear = |c: f32, below: bool| {
        let x = x_of(c).clamp(rect.left(), rect.right());
        if !x.is_finite() {
            return;
        }
        // Below the threshold lies left of it on a range from low to high, right of it on a reversed one.
        let left = below == (hi > lo);
        let part = if left { Rect::from_min_max(rect.min, pos2(x, rect.bottom())) } else { Rect::from_min_max(pos2(x, rect.top()), rect.max) };
        checkerboard(ui.painter(), part, t.panel, t.border);
        if x > rect.left() && x < rect.right() {
            ui.painter().vline(x, rect.y_range(), Stroke::new(2.0, t.accent));
        }
    };
    if let Some(b) = look.below {
        clear(b, true);
    }
    if let Some(a) = look.above {
        clear(a, false);
    }
    // The isotherm's band in its colour, over the transparency (it comes first).
    if let Some(i) = look.isotherm.filter(Isotherm::is_valid) {
        let (a, b) = (lo.min(hi), lo.max(hi));
        let (from, to) = (i.from.unwrap_or(a).max(a), i.to.unwrap_or(b).min(b));
        if from <= to {
            let (x0, x1) = (x_of(from), x_of(to));
            let (x0, x1) = (x0.min(x1).clamp(rect.left(), rect.right()), x0.max(x1).clamp(rect.left(), rect.right()));
            // At least a line, for a band of one temperature.
            let x0 = x0.min(rect.right() - 2.0);
            let band = Rect::from_min_max(pos2(x0, rect.top()), pos2(x1.max(x0 + 2.0), rect.bottom()));
            let [r, g, b] = i.colour;
            ui.painter().rect_filled(band, 0.0, Color32::from_rgb(r, g, b));
        }
    }
    // The surfaces at risk: at or below the critical temperature, in their colour over everything (they come first).
    if let Some(c) = look.risk.filter(|c| c.is_finite()) {
        let (a, b) = (lo.min(hi), lo.max(hi));
        if c >= a {
            let (x0, x1) = (x_of(a), x_of(c.min(b)));
            let (x0, x1) = (x0.min(x1).clamp(rect.left(), rect.right()), x0.max(x1).clamp(rect.left(), rect.right()));
            // At least a line, inside the bar.
            let x0 = x0.min(rect.right() - 2.0);
            let band = Rect::from_min_max(pos2(x0, rect.top()), pos2(x1.max(x0 + 2.0), rect.bottom()));
            let [r, g, b] = planck_thermogram::palette::RISK_COLOUR;
            ui.painter().rect_filled(band, 0.0, Color32::from_rgb(r, g, b));
        }
    }
    // An outline, so a palette's pale end stays visible on a light panel; the ends as handles.
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0, t.border), egui::StrokeKind::Outside);
    for x in [area.left(), area.right()] {
        ui.painter().rect_filled(Rect::from_center_size(pos2(x, area.center().y), vec2(4.0, area.height())), 2.0, t.text);
    }
    // Each alarm's limit: a line across the bar with a notch above it, named on hover.
    let mut near: Vec<&str> = Vec::new();
    for (c, name) in &look.limits {
        let x = x_of(*c);
        if !(x.is_finite() && x > rect.left() && x < rect.right()) {
            continue;
        }
        ui.painter().vline(x, rect.y_range(), Stroke::new(1.5, t.error));
        let top = rect.top();
        ui.painter().add(egui::Shape::convex_polygon(
            vec![pos2(x - 3.5, top - HANDLE), pos2(x + 3.5, top - HANDLE), pos2(x, top)],
            t.error,
            Stroke::NONE,
        ));
        if r.hover_pos().is_some_and(|p| (p.x - x).abs() <= MARKER) {
            near.push(name);
        }
    }
    if !near.is_empty() {
        r.clone().on_hover_text(near.join("\n"));
    }

    let markers = if look.colours > 0 { markers(ui, rect, look, generation) } else { None };
    let range = range_drag(ui, &r, area, rect, (lo, hi), generation);
    markers.or(range)
}

/// A checkerboard of `a` and `b` over `rect`, the sign of no colour.
fn checkerboard(painter: &egui::Painter, rect: Rect, a: Color32, b: Color32) {
    const CELL: f32 = 4.5;
    if !(rect.width() > 0.0 && rect.height() > 0.0) {
        return;
    }
    painter.rect_filled(rect, 0.0, a);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a bar's size in cells
    let (cols, rows) = ((rect.width() / CELL).ceil() as usize, (rect.height() / CELL).ceil() as usize);
    for row in 0..rows {
        for col in (row % 2..cols).step_by(2) {
            let min = pos2(rect.left() + col as f32 * CELL, rect.top() + row as f32 * CELL);
            let cell = Rect::from_min_max(min, pos2((min.x + CELL).min(rect.right()), (min.y + CELL).min(rect.bottom())));
            painter.rect_filled(cell, 0.0, b);
        }
    }
}

/// Dragging and double-clicking the bar (`r`, over `area`; the colours over `rect`).
fn range_drag(ui: &egui::Ui, r: &egui::Response, area: Rect, rect: Rect, (lo, hi): (f32, f32), generation: u64) -> Option<Change> {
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
    let r = r.clone().on_hover_text("Drag an end to move that bound, the middle to move both; double-click to fit to the image");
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

/// A marker under the bar for each break inside the range: dragged, it moves its break (kept between its
/// neighbours); right-clicked, the break goes (while two colours stay).
fn markers(ui: &mut egui::Ui, rect: Rect, look: &Look, generation: u64) -> Option<Change> {
    let t = theme::tokens(ui.ctx());
    let (lo, hi) = look.range;
    let (row, r) = ui
        .horizontal(|ui| {
            ui.add_space(INSET_LEFT);
            ui.allocate_exact_size(vec2(rect.width(), 10.0), Sense::click_and_drag())
        })
        .inner;
    let r = named(r, "Breaks on the colour bar");
    let x_of = |c: f32| rect.left() + rect.width() * ((c - lo) / (hi - lo));
    let shown: Vec<(usize, f32)> = look
        .breaks
        .iter()
        .enumerate()
        .map(|(i, &b)| (i, x_of(b)))
        .filter(|(_, x)| x.is_finite() && *x >= rect.left() && *x <= rect.right())
        .collect();
    let nearest = |x: f32| {
        shown.iter().copied().filter(|(_, mx)| (mx - x).abs() <= MARKER).min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map(|(i, _)| i)
    };
    let key = r.id.with("marker");
    let held: Option<(usize, f32, Vec<f32>, u64)> = ui.data(|d| d.get_temp(key)).filter(|h: &(usize, f32, Vec<f32>, u64)| h.3 == generation);
    for &(i, x) in &shown {
        let on = held.as_ref().is_some_and(|h| h.0 == i) || r.hover_pos().is_some_and(|p| nearest(p.x) == Some(i));
        let (w, colour) = if on { (6.0, t.text) } else { (5.0, t.accent) };
        ui.painter().add(egui::Shape::convex_polygon(
            vec![pos2(x, row.top()), pos2(x - w, row.bottom()), pos2(x + w, row.bottom())],
            colour,
            Stroke::NONE,
        ));
    }
    if r.hover_pos().is_some_and(|p| nearest(p.x).is_some()) || held.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    let r = r.on_hover_text("Drag a break to move it; right-click it to remove it");
    if r.secondary_clicked()
        && look.breaks.len() > 1
        && let Some(i) = r.interact_pointer_pos().and_then(|p| nearest(p.x))
    {
        let mut breaks = look.breaks.clone();
        breaks.remove(i);
        return Some(Change::Breaks(breaks));
    }
    if r.drag_started()
        && let Some(p) = ui.input(|i| i.pointer.press_origin())
        && let Some(i) = nearest(p.x)
    {
        ui.data_mut(|d| d.insert_temp(key, (i, p.x, look.breaks.clone(), generation)));
    }
    let stopped = r.drag_stopped();
    if !r.dragged() && !stopped {
        // A drag this row never saw end (it was hidden meanwhile) is forgotten.
        ui.data_mut(|d| d.remove::<(usize, f32, Vec<f32>, u64)>(key));
        return None;
    }
    let held: Option<(usize, f32, Vec<f32>, u64)> = ui.data(|d| d.get_temp(key)).filter(|h: &(usize, f32, Vec<f32>, u64)| h.3 == generation);
    if stopped {
        ui.data_mut(|d| d.remove::<(usize, f32, Vec<f32>, u64)>(key));
    }
    let (i, x0, start, _) = held?;
    let x = r.interact_pointer_pos().or_else(|| ui.input(|i| i.pointer.latest_pos()))?.x;
    let mut breaks = start.clone();
    let b = breaks.get_mut(i)?;
    *b += (x - x0) / rect.width() * (hi - lo);
    // Not past the range's ends.
    *b = b.clamp(lo.min(hi), lo.max(hi));
    let breaks = between_neighbours(breaks, i);
    (breaks.iter().all(|b| b.is_finite()) && breaks != look.breaks).then_some(Change::Breaks(breaks))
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

    #[test]
    fn a_break_stays_between_its_neighbours_however_close_they_are() {
        assert_eq!(between_neighbours(vec![10.0, 50.0, 30.0], 1), vec![10.0, 30.0f32.next_down(), 30.0]);
        assert_eq!(between_neighbours(vec![10.0, 0.0, 30.0], 1), vec![10.0, 10.0f32.next_up(), 30.0]);
        let (a, b) = (1000.0f32, 1000.0f32.next_up().next_up());
        let moved = between_neighbours(vec![a, 2000.0, b], 1);
        assert!(moved[0] < moved[1] && moved[1] < moved[2], "{moved:?}");
    }
}
