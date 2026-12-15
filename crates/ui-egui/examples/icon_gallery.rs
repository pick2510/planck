//! A contact sheet of every icon, grouped by where it is used and labelled as in the window: each at 32 px (big
//! ribbon button), 18 px (small button) and disabled, in the dark and the light theme. Rendered without a window:
//! `cargo run -p planck-ui-egui --example icon_gallery -- OUT.png`.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::process::ExitCode;
use std::sync::Arc;

use eframe::egui::{self, Align2, FontId, Rect, Sense, Theme, vec2};
use egui_kittest::Harness;
use egui_system_font_provider::SystemFontProvider;
use planck_ui_egui::icons::{self, Icon, IconColors};
use planck_ui_egui::theme;

/// Every icon, grouped as in the window, with its label there.
const SECTIONS: &[(&str, &[(Icon, &str)])] = &[
    (
        "File",
        &[
            (Icon::Open, "Open…"),
            (Icon::CloseFile, "Close"),
            (Icon::Previous, "Previous file"),
            (Icon::Next, "Next file"),
            (Icon::StopSearch, "Stop search"),
            (Icon::Panorama, "Panorama…"),
        ],
    ),
    (
        "Home",
        &[
            (Icon::ViewThermal, "Thermal"),
            (Icon::ViewOverlay, "Overlay"),
            (Icon::ViewVisible, "Visible photo"),
            (Icon::Palette, "Palette"),
            (Icon::Unit, "Unit"),
            (Icon::RangeFit, "Fit to image"),
            (Icon::RangeClimate, "Fit to climate"),
            (Icon::ZoomFit, "Fit"),
            (Icon::ZoomIn, "Zoom in"),
            (Icon::ZoomOut, "Zoom out"),
            (Icon::Zoom100, "1:1"),
        ],
    ),
    ("Tools", &[(Icon::Select, "Select"), (Icon::Hand, "Hand"), (Icon::Zoom, "Zoom")]),
    (
        "Measure",
        &[
            (Icon::Spot, "Spot"),
            (Icon::Box, "Box"),
            (Icon::Ellipse, "Ellipse"),
            (Icon::Polygon, "Polygon"),
            (Icon::Line, "Line"),
            (Icon::Polyline, "Polyline"),
            (Icon::Difference, "Difference"),
            (Icon::Formula, "Formula"),
            (Icon::Alarm, "Alarm"),
            (Icon::Wand, "Wand"),
            (Icon::HotSpots, "Hot spots"),
            (Icon::ColdSpots, "Cold spots"),
            (Icon::Profile, "Profile"),
            (Icon::Rename, "Rename"),
            (Icon::Remove, "Remove"),
            (Icon::Extremes, "Hottest / coldest"),
            (Icon::Params, "Parameters"),
            (Icon::ParamsReset, "Reset parameters"),
            (Icon::Uncertainty, "Uncertainty map"),
        ],
    ),
    (
        "Photo",
        &[
            (Icon::Edges, "Edges"),
            (Icon::Parallax, "Auto parallax"),
            (Icon::AlignCheck, "Check now"),
            (Icon::Shift, "Shift"),
            (Icon::ShiftReset, "Reset shift"),
        ],
    ),
    (
        "Export",
        &[
            (Icon::ExportPicture, "Picture…"),
            (Icon::ExportTemperatures, "Temperatures…"),
            (Icon::ExportUncertainty, "Uncertainty map…"),
            (Icon::ExportHumidity, "Surface humidity…"),
            (Icon::ExportFrsi, "fRsi map…"),
            (Icon::ExportMeasurements, "Measurements…"),
        ],
    ),
    (
        "Report blocks",
        &[
            (Icon::BlockTitle, "Title"),
            (Icon::BlockText, "Text"),
            (Icon::BlockNotes, "Notes"),
            (Icon::BlockColourBar, "Colour bar"),
            (Icon::BlockMeasurements, "Measurements"),
            (Icon::BlockDifferences, "Differences"),
            (Icon::BlockFormulas, "Formulas"),
            (Icon::BlockHistogram, "Histogram"),
            (Icon::BlockParameters, "Parameters"),
            (Icon::BlockProvenance, "Source"),
        ],
    ),
    ("Analysis", &[(Icon::SaveAnalysis, "Save analysis"), (Icon::ApplyAnalysis, "Apply analysis…"), (Icon::RevertAnalysis, "File's own")]),
    (
        "View",
        &[
            (Icon::ThemeLight, "Light"),
            (Icon::ThemeDark, "Dark"),
            (Icon::ThemeSystem, "Follow system"),
            (Icon::Smooth, "Smooth"),
            (Icon::Inspector, "Inspector"),
            (Icon::ToolPane, "Tool pane"),
            (Icon::Strip, "Folder strip"),
            (Icon::RibbonCollapse, "Minimise ribbon"),
            (Icon::RibbonExpand, "Expand ribbon"),
            (Icon::Report, "Report"),
            (Icon::Compare, "Compare…"),
            (Icon::Register, "Register"),
            (Icon::DifferenceMap, "Difference map"),
        ],
    ),
    ("File menu", &[(Icon::Quit, "Quit")]),
    ("Help", &[(Icon::Keyboard, "Shortcuts"), (Icon::About, "About")]),
    ("Inspector", &[(Icon::MapPin, "Map")]),
];

const COLUMNS: usize = 10;
const CELL: egui::Vec2 = egui::Vec2::new(124.0, 78.0);
const HEADING: f32 = 26.0;
const TITLE: f32 = 34.0;

fn panel_height() -> f32 {
    let mut h = TITLE;
    for (_, items) in SECTIONS {
        #[allow(clippy::cast_precision_loss)]
        let rows = items.len().div_ceil(COLUMNS) as f32;
        h += HEADING + rows * CELL.y;
    }
    h + 8.0
}

fn main() -> ExitCode {
    let Some(out) = std::env::args_os().nth(1) else {
        eprintln!("usage: icon_gallery OUT.png");
        return ExitCode::from(2);
    };
    // Every icon exactly once.
    for icon in Icon::ALL {
        let n = SECTIONS.iter().flat_map(|(_, items)| items.iter()).filter(|(i, _)| *i == icon).count();
        if n != 1 {
            eprintln!("error: {icon:?} is on the sheet {n} times");
            return ExitCode::from(1);
        }
    }
    #[allow(clippy::cast_precision_loss)]
    let width = CELL.x * COLUMNS as f32 + 24.0;
    let panel = panel_height();
    let mut h = Harness::builder()
        .with_size(vec2(width, panel * 2.0))
        .with_pixels_per_point(2.0)
        .allow_missing_glyphs()
        .with_context_setup(|ctx| ctx.add_font_provider(Arc::new(SystemFontProvider::new())))
        .build_ui(move |ui| {
            for th in [Theme::Dark, Theme::Light] {
                let t = theme::of(th);
                let colors = IconColors::of(th);
                let (rect, _) = ui.allocate_exact_size(vec2(width, panel), Sense::hover());
                let p = ui.painter_at(rect);
                p.rect_filled(rect, 0.0, t.bar);
                let name = if th == Theme::Dark { "planck icons · dark" } else { "planck icons · light" };
                p.text(rect.min + vec2(12.0, 10.0), Align2::LEFT_TOP, name, FontId::proportional(15.0), t.text);
                p.text(rect.right_top() + vec2(-12.0, 12.0), Align2::RIGHT_TOP, "32 px · 18 px · disabled", FontId::proportional(11.0), t.muted);
                let mut y = rect.min.y + TITLE;
                for (section, items) in SECTIONS {
                    p.text(egui::pos2(rect.min.x + 12.0, y + 6.0), Align2::LEFT_TOP, *section, FontId::proportional(12.0), t.accent);
                    p.hline(rect.min.x + 12.0 + 70.0..=rect.max.x - 12.0, y + 13.0, egui::Stroke::new(1.0, t.border));
                    y += HEADING;
                    for (n, (icon, label)) in items.iter().enumerate() {
                        #[allow(clippy::cast_precision_loss)]
                        let (c, r) = ((n % COLUMNS) as f32, (n / COLUMNS) as f32);
                        let cell = Rect::from_min_size(egui::pos2(rect.min.x + 12.0 + c * CELL.x, y + r * CELL.y), CELL);
                        p.rect_filled(cell.shrink(3.0), 6.0, t.card);
                        let big = Rect::from_center_size(cell.min + vec2(28.0, 28.0), vec2(32.0, 32.0));
                        let small = Rect::from_center_size(cell.min + vec2(64.0, 28.0), vec2(18.0, 18.0));
                        let off = Rect::from_center_size(cell.min + vec2(94.0, 28.0), vec2(18.0, 18.0));
                        icons::paint(&p, big, *icon, colors);
                        icons::paint(&p, small, *icon, colors);
                        icons::paint(&p, off, *icon, colors.disabled());
                        p.text(cell.min + vec2(12.0, 52.0), Align2::LEFT_TOP, *label, FontId::proportional(11.0), t.text);
                    }
                    #[allow(clippy::cast_precision_loss)]
                    let rows = items.len().div_ceil(COLUMNS) as f32;
                    y += rows * CELL.y;
                }
            }
        });
    h.run_steps(2);
    let image = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| h.render())) {
        Ok(Ok(i)) => i,
        Ok(Err(e)) => {
            eprintln!("error: rendering: {e}");
            return ExitCode::from(1);
        }
        Err(_) => {
            eprintln!("error: rendering failed (no usable GPU adapter?)");
            return ExitCode::from(1);
        }
    };
    if let Err(e) = image.save(&out) {
        eprintln!("error: {}: {e}", std::path::Path::new(&out).display());
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}
