//! A contact sheet of the measurement tools' cursors, each over the colours a thermal picture shows (black, the
//! coldest of some palettes, cold blue, green, hot orange, the pale yellow and white the hottest take, and the
//! photo's grey), at the window's scale; dark over the light colours. Rendered without a window: `cargo run -p planck-ui-egui --example cursor_gallery -- OUT.png`.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::process::ExitCode;
use std::sync::Arc;

use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, vec2};
use egui_kittest::Harness;
use egui_system_font_provider::SystemFontProvider;
use planck_ui_egui::cursors::{self, Cursor};

const BACKGROUNDS: [(Color32, &str); 7] = [
    (Color32::BLACK, "coldest"),
    (Color32::from_rgb(0x1b, 0x2a, 0x8c), "cold"),
    (Color32::from_rgb(0x2e, 0xa0, 0x4a), "mid"),
    (Color32::from_rgb(0xf0, 0x6a, 0x1a), "hot"),
    (Color32::from_rgb(0xff, 0xf4, 0xc4), "hottest"),
    (Color32::WHITE, "white"),
    (Color32::from_rgb(0x8a, 0x8a, 0x86), "photo"),
];
const CELL: egui::Vec2 = egui::Vec2::new(64.0, 56.0);
const LABEL: f32 = 104.0;
const TOP: f32 = 22.0;

fn name(c: Cursor) -> &'static str {
    match c {
        Cursor::Spot => "Spot",
        Cursor::Box => "Box",
        Cursor::Ellipse => "Ellipse",
        Cursor::Polygon => "Polygon",
        Cursor::PolygonClose => "Polygon, closing",
        Cursor::Line => "Line",
        Cursor::Polyline => "Polyline",
        Cursor::Wand => "Magic wand",
        Cursor::ZoomIn => "Zoom in",
        Cursor::ZoomOut => "Zoom out (Alt)",
    }
}

fn main() -> ExitCode {
    let Some(out) = std::env::args_os().nth(1) else {
        eprintln!("usage: cursor_gallery OUT.png");
        return ExitCode::from(2);
    };
    #[allow(clippy::cast_precision_loss)]
    let size = vec2(LABEL + CELL.x * BACKGROUNDS.len() as f32 + 8.0, TOP + CELL.y * Cursor::ALL.len() as f32 + 8.0);
    let mut h = Harness::builder()
        .with_size(size)
        .with_pixels_per_point(2.0)
        .allow_missing_glyphs()
        .with_context_setup(|ctx| ctx.add_font_provider(Arc::new(SystemFontProvider::new())))
        .build_ui(move |ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let p = ui.painter_at(rect);
            p.rect_filled(rect, 0.0, Color32::from_rgb(0x24, 0x22, 0x20));
            for (k, (_, label)) in BACKGROUNDS.iter().enumerate() {
                #[allow(clippy::cast_precision_loss)]
                let x = rect.min.x + LABEL + CELL.x * (k as f32 + 0.5);
                p.text(egui::pos2(x, rect.min.y + 6.0), Align2::CENTER_TOP, *label, FontId::proportional(11.0), Color32::LIGHT_GRAY);
            }
            for (r, c) in Cursor::ALL.into_iter().enumerate() {
                #[allow(clippy::cast_precision_loss)]
                let y = rect.min.y + TOP + CELL.y * r as f32;
                p.text(egui::pos2(rect.min.x + 8.0, y + CELL.y / 2.0), Align2::LEFT_CENTER, name(c), FontId::proportional(12.0), Color32::WHITE);
                for (k, (bg, _)) in BACKGROUNDS.iter().enumerate() {
                    #[allow(clippy::cast_precision_loss)]
                    let cell = Rect::from_min_size(egui::pos2(rect.min.x + LABEL + CELL.x * k as f32, y), CELL);
                    p.rect_filled(cell, 0.0, *bg);
                    cursors::paint(&p, cursors::point_in(cell.min, CELL), c, cursors::is_light(*bg));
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
