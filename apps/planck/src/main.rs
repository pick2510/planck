//! `planck`: desktop viewer for thermograms.

// No console window for the GUI on Windows (release builds).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

#[cfg(target_os = "macos")]
mod menu;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use eframe::egui::ThemePreference;
use planck_engine::Prefs;
use planck_thermogram::{Mode, Palette};
use planck_ui_egui::{App, Start, theme};

/// View thermograms: temperatures under the cursor, palettes, ranges, the visible photo, export.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Thermogram to open (radiometric JPEG, FFF, single-band TIFF or 16-bit PNG).
    file: Option<PathBuf>,
    /// Render a few frames, save the window as PNG and exit (for checks without looking at the window).
    #[arg(long, value_name = "PNG")]
    screenshot: Option<PathBuf>,
    /// What to show first: thermal, overlay or visible.
    #[arg(long, default_value = "thermal", value_parser = parse_mode)]
    mode: Mode,
    /// Strength of the photo's edges on the thermal image at start, 0–100 %.
    #[arg(long, default_value_t = 0.0)]
    edges: f32,
    /// Palette at start: camera (the file's own), hot-metal, turbo, inferno, … (default: the last one chosen in
    /// the window, else camera)
    #[arg(long, value_parser = parse_palette)]
    palette: Option<Palette>,
    /// Smooth the picture between pixels (default: show the pixels).
    #[arg(long)]
    smooth: bool,
    /// Theme for this run: system, light or dark (default: the one chosen last in the window, else the system's).
    #[arg(long, value_parser = parse_theme)]
    theme: Option<ThemePreference>,
}

fn parse_theme(s: &str) -> Result<ThemePreference, String> {
    theme::parse_choice(s).ok_or_else(|| format!("unknown theme {s:?} (use system, light or dark)"))
}

fn parse_mode(s: &str) -> Result<Mode, String> {
    Mode::parse(s).ok_or_else(|| format!("unknown mode {s:?} (use thermal, overlay or visible)"))
}

fn parse_palette(s: &str) -> Result<Palette, String> {
    Palette::parse(s).ok_or_else(|| format!("unknown palette {s:?}"))
}

/// The window icon (see `assets/icon/`); an empty icon if it cannot be decoded.
fn icon() -> eframe::egui::IconData {
    image::load_from_memory(include_bytes!("../../../assets/icon/planck-256.png"))
        .map(|i| {
            let i = i.to_rgba8();
            eframe::egui::IconData { width: i.width(), height: i.height(), rgba: i.into_raw() }
        })
        .unwrap_or_default()
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let (Some(file), Some(shot)) = (&cli.file, &cli.screenshot)
        && planck_thermogram::same_file(file, shot)
    {
        eprintln!("error: refusing to write the screenshot over the thermogram");
        return ExitCode::from(1);
    }
    let state = App::new(Start {
        file: cli.file,
        screenshot: cli.screenshot,
        mode: cli.mode,
        edges: (cli.edges / 100.0).clamp(0.0, 1.0),
        palette: cli.palette,
        interpolate: cli.smooth,
        theme: cli.theme,
        prefs: Prefs::default_path(),
        ..Start::default()
    });
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([640.0, 420.0])
            .with_title("planck")
            .with_app_id("planck")
            .with_drag_and_drop(true)
            .with_icon(icon()),
        ..Default::default()
    };
    match eframe::run_native("planck", options, Box::new(move |cc| Ok(Box::new(Shell::new(state, &cc.egui_ctx))))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

/// The window: the viewer, and on macOS the menu bar, whose choices run before each frame.
struct Shell {
    app: App,
    #[cfg(target_os = "macos")]
    menu: Option<menu::MenuBar>,
}

impl Shell {
    #[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
    fn new(app: App, ctx: &eframe::egui::Context) -> Self {
        Shell {
            app,
            #[cfg(target_os = "macos")]
            menu: menu::MenuBar::new(ctx),
        }
    }
}

// `App` implements only `ui`: should it implement more of `eframe::App` (`save`, `on_exit`, …), pass them on here.
impl eframe::App for Shell {
    // Before each frame, and also while the window is minimised (when there is none): a menu item chosen then runs now.
    #[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
    fn logic(&mut self, ctx: &eframe::egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(target_os = "macos")]
        if let Some(menu) = &mut self.menu {
            // Under the same last-resort guard as the window's own controls.
            let app = &mut self.app;
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| menu.run_chosen(app, ctx))).is_err() {
                self.app.report("error: internal error in a menu command; please report it with the file that caused it");
            }
            // Also while minimised, when no frame follows to do it: what a chosen item started in the background
            // (Next File's folder search) is taken in, then the items greyed for it. Taking in a file reads it, so
            // this is guarded too.
            let app = &mut self.app;
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.poll_background())) {
                Ok(true) => ctx.request_repaint_after(std::time::Duration::from_millis(50)),
                Ok(false) => {}
                Err(_) => self.app.report("error: internal error while opening a file; please report it with the file that caused it"),
            }
            menu.grey_out(&self.app);
        }
    }

    fn ui(&mut self, ui: &mut eframe::egui::Ui, frame: &mut eframe::Frame) {
        self.app.ui(ui, frame);
        #[cfg(target_os = "macos")]
        if let Some(menu) = &mut self.menu {
            menu.grey_out(&self.app);
        }
    }
}
