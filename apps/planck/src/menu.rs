//! The macOS menu bar: a minimal one, as Mac apps have (the app menu, File, View, Window, Help). Each of planck's
//! items does what its ribbon control does (a command by id; Open… shows the file dialog) and is greyed out when it
//! can't now; the system's own items (Hide, Minimise, Full Screen, …) are macOS's.
//!
//! The menu bar takes the keys it lists: planck's Cmd+O, Cmd+S, Cmd+Shift+S, Cmd+W (Close: the file, as File ›
//! Close in the window; the window itself closes by its button or Cmd+Q) and Cmd+Q, and the system items' Cmd+H,
//! Cmd+Opt+H, Cmd+M and Ctrl+Cmd+F. Other keys (arrows, single letters, Cmd+V for pasting) stay with the window,
//! where text fields need them too.

use std::sync::mpsc;

use eframe::egui;
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use planck_ui_egui::App;
use serde_json::{Value, json};

/// One of planck's items: the command it runs and with what (`ui.open`: the file dialog, which is no command).
struct Item {
    item: MenuItem,
    command: &'static str,
    params: Value,
    enabled: bool,
}

const OPEN_DIALOG: &str = "ui.open";
const SAVE_AS_DIALOG: &str = "ui.saveAnalysisAs";

pub struct MenuBar {
    /// Kept alive: the menu bar shows it.
    _menu: Menu,
    items: Vec<Item>,
    events: mpsc::Receiver<MenuEvent>,
}

impl MenuBar {
    /// Builds the menu bar and puts it in place of the default one. A chosen item wakes the window (`ctx`).
    pub fn new(ctx: &egui::Context) -> Option<MenuBar> {
        let mut items = Vec::new();
        let mut item = |label: &str, command: &'static str, params: Value, key: Option<Code>| {
            let id = format!("planck:{}", items.len());
            // Save Analysis As… takes Shift too.
            let mods = if command == SAVE_AS_DIALOG { Modifiers::META | Modifiers::SHIFT } else { Modifiers::META };
            let item = MenuItem::with_id(id, label, true, key.map(|k| Accelerator::new(mods, k)));
            items.push(Item { item: item.clone(), command, params, enabled: true });
            item
        };
        let about = item("About planck", "ui.about", Value::Null, None);
        let quit = item("Quit planck", "ui.quit", Value::Null, Some(Code::KeyQ));
        let open = item("Open…", OPEN_DIALOG, Value::Null, Some(Code::KeyO));
        let save = item("Save Analysis", "analysis.save", Value::Null, Some(Code::KeyS));
        let save_as = item("Save Analysis As…", SAVE_AS_DIALOG, Value::Null, Some(Code::KeyS));
        let close = item("Close", "file.close", Value::Null, Some(Code::KeyW));
        let previous = item("Previous File", "file.previous", Value::Null, None);
        let next = item("Next File", "file.next", Value::Null, None);
        let thermal = item("Thermal", "view.mode", json!({ "mode": "thermal" }), None);
        let overlay = item("Overlay", "view.mode", json!({ "mode": "overlay" }), None);
        let visible = item("Visible Photo", "view.mode", json!({ "mode": "visible" }), None);
        let fit = item("Fit to Window", "ui.fit", Value::Null, None);
        let actual = item("Actual Size", "ui.zoom100", Value::Null, None);
        let zoom_in = item("Zoom In", "ui.zoomIn", Value::Null, None);
        let zoom_out = item("Zoom Out", "ui.zoomOut", Value::Null, None);
        let inspector = item("Show or Hide Inspector", "ui.inspector", Value::Null, None);
        let strip = item("Show or Hide Folder Strip", "ui.strip", Value::Null, None);
        let shortcuts = item("Keyboard Shortcuts", "ui.shortcuts", Value::Null, None);
        let sep = PredefinedMenuItem::separator;

        let app = Submenu::with_items(
            "planck",
            true,
            &[
                &about,
                &sep(),
                &PredefinedMenuItem::services(None),
                &sep(),
                &PredefinedMenuItem::hide(None),
                &PredefinedMenuItem::hide_others(None),
                &PredefinedMenuItem::show_all(None),
                &sep(),
                &quit,
            ],
        )
        .ok()?;
        let file = Submenu::with_items("File", true, &[&open, &close, &sep(), &save, &save_as, &sep(), &previous, &next]).ok()?;
        let view = Submenu::with_items(
            "View",
            true,
            &[
                &thermal,
                &overlay,
                &visible,
                &sep(),
                &fit,
                &actual,
                &zoom_in,
                &zoom_out,
                &sep(),
                &inspector,
                &strip,
                &sep(),
                &PredefinedMenuItem::fullscreen(None),
            ],
        )
        .ok()?;
        let window = Submenu::with_items(
            "Window",
            true,
            &[&PredefinedMenuItem::minimize(None), &PredefinedMenuItem::maximize(None), &sep(), &PredefinedMenuItem::bring_all_to_front(None)],
        )
        .ok()?;
        let help = Submenu::with_items("Help", true, &[&shortcuts]).ok()?;
        let menu = Menu::with_items(&[&app, &file, &view, &window, &help]).ok()?;
        menu.init_for_nsapp();
        window.set_as_windows_menu_for_nsapp();
        help.set_as_help_menu_for_nsapp();

        // A choice arrives outside the window's events: it is passed on and the window drawn, so it runs now.
        let (tx, events) = mpsc::channel();
        let ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            let _ = tx.send(e);
            ctx.request_repaint();
        })));
        Some(MenuBar { _menu: menu, items, events })
    }

    /// Runs the items chosen since the last frame (before the frame, so it shows what they did).
    pub fn run_chosen(&mut self, app: &mut App, ctx: &egui::Context) {
        while let Ok(e) = self.events.try_recv() {
            if let Some(it) = self.items.iter().find(|it| it.item.id() == &e.id) {
                if it.command == OPEN_DIALOG {
                    app.show_open_dialog();
                } else if it.command == SAVE_AS_DIALOG {
                    app.show_save_analysis_dialog();
                } else if it.command == "ui.quit" {
                    // Closed now: `ui.quit` would close the window only in its next frame, and none comes while it is minimised.
                    app.save_before_closing();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                } else {
                    // An error shows in the status bar, as for a ribbon button.
                    let _ = app.command(it.command, &it.params);
                }
            }
        }
    }

    /// Greys out the items that can't run now (after the frame, so it counts what the frame changed).
    pub fn grey_out(&mut self, app: &App) {
        for it in &mut self.items {
            let id = match it.command {
                OPEN_DIALOG => "file.open",
                SAVE_AS_DIALOG => "analysis.save",
                id => id,
            };
            let enabled = app.disabled_reason(id, &it.params).is_none();
            if enabled != it.enabled {
                it.item.set_enabled(enabled);
                it.enabled = enabled;
            }
        }
    }
}
