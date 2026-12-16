//! The viewer driven headless (no window, no display): egui_kittest runs the real app and finds controls through
//! their accessibility labels.

use std::path::{Path, PathBuf};

// The synthetic radiometric files the reading crate's tests build.
#[allow(dead_code, reason = "shared with the reading crate's tests, which use more of it")]
#[path = "../../../thermogram/tests/it/fixture.rs"]
mod fixture;
use std::sync::Arc;

use eframe::egui::{self, Key, Theme, ThemePreference};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_system_font_provider::SystemFontProvider;
use planck_thermogram::compose::Mode;
use planck_ui_egui::theme::{self, DARK, LIGHT, contrast};
use planck_ui_egui::{App, Start, UI_COMMANDS};
use serde_json::json;

fn testfile(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testfiles").join(name)
}

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("planck-ui-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A 16-bit centikelvin PNG at `c` °C.
/// A radiometric JPEG with a photo (for edges, overlay and the parameters), written to `dir`.
fn radiometric(dir: &Path) -> PathBuf {
    let path = dir.join("r.jpg");
    std::fs::write(&path, fixture::Builder::pattern_with_photo(64, 48, 2.0, (0.0, 0.0)).jpeg()).unwrap();
    path
}

fn png16(path: &Path, c: f32) {
    let ck = ((c + 273.15) * 100.0).round() as u16;
    image::ImageBuffer::<image::Luma<u16>, _>::from_fn(8, 6, |_, _| image::Luma([ck])).save(path).unwrap();
}

/// The viewer in a headless harness, with the system's fonts as the real window has them (for ← → ◀ ▶ ✕). A glyph
/// missing on the machine draws as a box rather than failing: these tests check behaviour, not fonts.
fn harness(start: Start) -> Harness<'static, App> {
    harness_with(start, |_| {})
}

/// [`harness`] with more set up on the context before the viewer's first frame.
fn harness_with(start: Start, setup: impl FnOnce(&egui::Context) + 'static) -> Harness<'static, App> {
    Harness::builder()
        .with_size(egui::vec2(1200.0, 800.0))
        .allow_missing_glyphs()
        .with_context_setup(move |ctx| {
            ctx.add_font_provider(Arc::new(SystemFontProvider::new()));
            setup(ctx);
        })
        .build_eframe(move |_| App::new(start))
}

/// Frames until background work (folder search, parallax fit) is done; fails if it never is.
fn settle(h: &mut Harness<'_, App>) {
    for _ in 0..5000 {
        h.step();
        if !h.state().busy() {
            h.run_steps(3);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("background work did not finish");
}

#[test]
fn theme_follows_the_system_else_dark_and_a_choice_is_kept() {
    let dir = temp_dir("theme");
    let prefs = dir.join("cfg").join("prefs.json");
    // No system theme under the test harness: dark, whatever egui would fall back to.
    let mut h = harness_with(Start { prefs: Some(prefs.clone()), ..Start::default() }, |ctx| ctx.options_mut(|o| o.fallback_theme = Theme::Light));
    h.run_steps(2);
    assert_eq!(h.state().theme(), ThemePreference::System);
    assert_eq!(h.ctx.theme(), Theme::Dark);
    assert!(!prefs.exists(), "nothing written until a choice is made");
    h.state_mut().command("ui.theme", &json!({"mode": "light"})).unwrap();
    h.run_steps(2);
    assert_eq!(h.ctx.theme(), Theme::Light);
    assert!(std::fs::read_to_string(&prefs).unwrap().contains("\"light\""));
    // The next start shows the saved theme; a theme given for one run wins without being saved.
    let mut h = harness(Start { prefs: Some(prefs.clone()), ..Start::default() });
    h.run_steps(2);
    assert_eq!(h.ctx.theme(), Theme::Light);
    let mut h = harness(Start { prefs: Some(prefs.clone()), theme: Some(ThemePreference::Dark), ..Start::default() });
    h.run_steps(2);
    assert_eq!(h.ctx.theme(), Theme::Dark);
    assert!(std::fs::read_to_string(&prefs).unwrap().contains("\"light\""));
}

#[test]
fn the_view_tab_switches_the_theme() {
    let mut h = harness(Start::default());
    h.run_steps(2);
    h.get_by_role_and_label(Role::Tab, "View").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Light").click();
    h.run_steps(2);
    assert_eq!(h.state().theme(), ThemePreference::Light);
    assert_eq!(h.ctx.theme(), Theme::Light);
}

#[test]
fn ui_commands_check_their_parameters() {
    let mut h = harness(Start::default());
    // Every listed command is one the window runs, and refuses parameters it doesn't take.
    for c in UI_COMMANDS {
        assert!(!c.label.is_empty() && c.id.starts_with("ui."));
        if let Err(e) = h.state_mut().command(c.id, &json!({})) {
            assert!(!e.starts_with("unknown command"), "{}: {e}", c.id);
        }
        let e = h.state_mut().command(c.id, &json!({"nonsense": 1})).unwrap_err();
        assert!(e.contains("nonsense"), "{}: {e}", c.id);
    }
    h.state_mut().command("ui.ribbon", &json!({"on": false})).unwrap();
    assert!(h.state_mut().command("ui.ribbon", &json!({"on": "yes"})).is_err());
    // Success keeps the status line; an error replaces it.
    let before = h.state().session().status.clone();
    h.state_mut().command("ui.theme", &json!({"mode": "dark"})).unwrap();
    assert_eq!(h.state().session().status, before);
    for bad in [json!({}), json!({"mode": "blue"}), json!({"mode": 1}), json!({"mode": "dark", "x": 1}), json!([1])] {
        assert!(h.state_mut().command("ui.theme", &bad).is_err(), "{bad}");
    }
    assert!(h.state_mut().command("ui.nothing", &json!(null)).is_err());
    // Engine commands too, with their reasons.
    assert_eq!(h.state_mut().command("measure.addSpot", &json!(null)).unwrap_err(), "Open a thermogram first");
    assert!(h.state().session().status.starts_with("error: "));
}

#[test]
fn both_themes_are_readable() {
    for t in [DARK, LIGHT] {
        for bg in [t.canvas, t.bar, t.panel, t.card, t.field] {
            assert!(contrast(t.text, bg) >= 7.0, "text {:?} on {bg:?}", t.text);
            assert!(contrast(t.muted, bg) >= 4.5, "muted {:?} on {bg:?}", t.muted);
            assert!(contrast(t.error, bg) >= 4.5, "error {:?} on {bg:?}", t.error);
        }
        // The accent marks titles and choices on bars and panels.
        for bg in [t.bar, t.panel] {
            assert!(contrast(t.accent, bg) >= 4.5, "accent {:?} on {bg:?}", t.accent);
            assert!(contrast(t.warn, bg) >= 4.5, "warn {:?} on {bg:?}", t.warn);
        }
    }
    assert_eq!(theme::of(Theme::Light), LIGHT);
    for p in [ThemePreference::System, ThemePreference::Light, ThemePreference::Dark] {
        assert_eq!(theme::parse_choice(theme::choice_id(p)), Some(p));
    }
}

#[test]
fn buttons_and_keys_drive_the_viewer() {
    let dir = temp_dir("keys");
    png16(&dir.join("a.png"), 20.0);
    png16(&dir.join("b.png"), 30.0);
    let mut h = harness(Start { file: Some(dir.join("a.png")), ..Start::default() });
    settle(&mut h);
    assert_eq!(h.state().session().position(), Some((0, 2)));
    // → opens the next file, ← the previous one.
    h.key_press(Key::ArrowRight);
    settle(&mut h);
    assert_eq!(h.state().session().position(), Some((1, 2)));
    h.key_press(Key::ArrowLeft);
    settle(&mut h);
    assert_eq!(h.state().session().position(), Some((0, 2)));
    // I toggles smoothing.
    assert!(!h.state().session().view().interpolate);
    h.key_press(Key::I);
    h.run_steps(2);
    assert!(h.state().session().view().interpolate);
    // + Spot adds a measurement in the middle (the Image card folded, so the button is in view).
    h.get_by_label("Image").click();
    h.run_steps(2);
    h.get_by_label("+ Spot").click();
    h.run_steps(2);
    assert_eq!(h.state().session().doc().unwrap().measurements.len(), 1);
}

#[test]
fn mode_buttons_switch_what_is_shown() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    h.get_by_role_and_label(Role::Button, "Overlay").click();
    settle(&mut h);
    assert_eq!(h.state().session().view().mode, Mode::Overlay);
    h.get_by_role_and_label(Role::Button, "Visible photo").click();
    h.run_steps(2);
    assert_eq!(h.state().session().view().mode, Mode::Visible);
}

#[test]
fn every_control_has_a_name() {
    // Empty window, then each kind of file with its panels filled, measurements and the theme menu open.
    let mut h = harness(Start::default());
    h.run_steps(2);
    h.check_accessibility();
    for (file, mode) in [("flir_c2.jpg", "overlay"), ("IR000574.BMT", "thermal"), ("infratec_varioscan-hr_camera-raw.irb", "thermal")] {
        let mut h = harness(Start { file: Some(testfile(file)), ..Start::default() });
        settle(&mut h);
        h.state_mut().command("view.mode", &json!({ "mode": mode })).unwrap();
        h.state_mut().command("measure.addSpot", &json!(null)).unwrap();
        h.state_mut().command("measure.addBox", &json!(null)).unwrap();
        h.state_mut().command("view.markExtremes", &json!({"on": true})).unwrap();
        // A polyline, picked in the inspector: its profile window shows.
        h.state_mut().command("measure.add", &json!({ "items": [{ "shape": "1,1;5,4;9,2", "name": "Path" }] })).unwrap();
        settle(&mut h);
        // Scrolled to first: a long list of the camera's measurements reaches below the inspector's view.
        // (The scroll lands a few frames later.)
        h.get_by_label("Path").scroll_to_me();
        h.run_steps(6);
        h.get_by_label("Path").click();
        h.run_steps(2);
        h.key_press(Key::Escape); // ends the rename the click starts
        assert!(plot_shown(&mut h, "Path"), "{file}");
        h.check_accessibility();
        // Every tab of the ribbon, in both themes.
        for theme in ["dark", "light"] {
            h.state_mut().command("ui.theme", &json!({ "mode": theme })).unwrap();
            for tab in ["Home", "Measure", "Photo", "Export", "View", "Help"] {
                h.get_by_role_and_label(Role::Tab, tab).click();
                h.run_steps(2);
                h.check_accessibility();
            }
        }
    }
}

/// Every tab's controls, with a file open and without.
fn every_tab(h: &mut Harness<'_, App>, mut each: impl FnMut(&mut Harness<'_, App>, &str)) {
    for tab in ["Home", "Measure", "Photo", "Export", "View", "Help"] {
        h.get_by_role_and_label(Role::Tab, tab).click();
        h.run_steps(2);
        each(h, tab);
    }
}

#[test]
fn every_ribbon_control_runs_a_known_command() {
    for start in [Start::default(), Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() }] {
        let mut h = harness(start);
        settle(&mut h);
        let mut seen = 0;
        every_tab(&mut h, |h, tab| {
            let controls = h.state().ribbon_controls().to_vec();
            assert!(controls.iter().filter(|(place, _)| place.starts_with(tab)).count() > 1, "{tab}: {controls:?}");
            for (place, id) in controls {
                let known = planck_engine::cmd::find(id).is_some() || UI_COMMANDS.iter().any(|c| c.id == id);
                assert!(known, "{place}: {id} is not a command");
                // A command sits in the ribbon where it says it is (the header and File menu repeat some).
                // (The tool pane holds the Measure tab's tools.)
                if let Some(c) = planck_engine::cmd::find(id).filter(|_| place != "Header" && place != "Tools") {
                    assert_eq!(c.location, place, "{id}");
                }
            }
            seen += 1;
        });
        assert_eq!(seen, 6);
    }
}

#[test]
fn a_disabled_control_says_why() {
    let mut h = harness_with(Start::default(), |ctx| ctx.global_style_mut(|s| s.interaction.tooltip_delay = 0.0));
    h.run_steps(2);
    h.get_by_role_and_label(Role::Tab, "Measure").click();
    h.run_steps(2);
    let difference = h.get_by_role_and_label(Role::Button, "Difference");
    assert!(difference.accesskit_node().is_disabled());
    difference.hover();
    h.run_steps(3);
    assert!(h.query_by_label_contains("Open a thermogram first").is_some());
}

#[test]
fn the_ribbon_minimises_and_its_choice_is_kept() {
    let dir = temp_dir("ribbon");
    let prefs = dir.join("prefs.json");
    let mut h = harness(Start { prefs: Some(prefs.clone()), ..Start::default() });
    h.run_steps(2);
    assert_eq!(h.query_all_by_role_and_label(Role::Button, "Open…").count(), 2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::F1);
    h.run_steps(2);
    assert!(h.state().ribbon_minimized());
    // Only the header's Open is left; a tab shows its ribbon for a moment.
    assert_eq!(h.query_all_by_role_and_label(Role::Button, "Open…").count(), 1);
    h.get_by_role_and_label(Role::Tab, "Home").click();
    h.run_steps(2);
    assert_eq!(h.query_all_by_role_and_label(Role::Button, "Open…").count(), 2);
    assert!(std::fs::read_to_string(&prefs).unwrap().contains("\"ribbonMinimized\": true"));
    let mut h = harness(Start { prefs: Some(prefs.clone()), ..Start::default() });
    h.run_steps(2);
    assert!(h.state().ribbon_minimized());
    // F1 shows the shortcuts.
    h.key_press(Key::F1);
    h.run_steps(2);
    assert!(h.state().shortcuts_shown());
    assert!(h.query_all_by_label("Keyboard shortcuts").count() > 0);
}

#[test]
fn parameters_without_a_number_where_unused_are_the_files() {
    // A FLIR file made here whose window's temperature has no number (a window letting everything through: unused).
    let dir = temp_dir("nan-parameters");
    let b = fixture::Builder { window_c_none: true, ..fixture::Builder::gradient(12, 8, 10.0, 40.0) };
    std::fs::write(dir.join("a.jpg"), b.jpeg()).unwrap();
    let mut h = harness(Start { file: Some(dir.join("a.jpg")), ..Start::default() });
    settle(&mut h);
    assert!(h.state().session().doc().unwrap().t.metadata.radiometry.unwrap().window_c.is_nan());
    let generation = h.state().session().generation();
    h.run_steps(4);
    // Nothing to reset, in the inspector nor on the ribbon, and the parameters shown are no edit to apply.
    assert!(h.query_by_label("Reset to the file's values").is_none());
    h.get_by_role_and_label(Role::Tab, "Measure").click();
    h.run_steps(2);
    assert!(h.get_by_role_and_label(Role::Button, "Reset to the file's").accesskit_node().is_disabled());
    assert_eq!(h.state().session().generation(), generation, "nothing recomputed");
    assert!(!h.state().session().unsaved());
}

#[test]
fn differences_are_added_picked_and_removed_in_the_measurements_card() {
    // 16 × 10, each pixel 20 °C + its column.
    let dir = temp_dir("differences");
    #[allow(clippy::cast_precision_loss)]
    let celsius: Vec<f32> = (0..160).map(|i| 20.0 + (i % 16) as f32).collect();
    let t = planck_thermogram::Thermogram::new(16, 10, celsius, planck_thermogram::SourceFormat::Tiff).unwrap();
    planck_thermogram::plain::write_tiff(&t, &dir.join("a.tiff")).unwrap();
    let mut h = harness(Start { file: Some(dir.join("a.tiff")), ..Start::default() });
    settle(&mut h);
    for card in ["image", "histogram"] {
        h.state_mut().command("ui.card", &json!({ "card": card, "on": false })).unwrap();
    }
    assert!(h.get_by_label("+ Difference").accesskit_node().is_disabled(), "nothing to take a difference of");
    h.state_mut()
        .command("measure.add", &json!({ "items": [{ "shape": [2, 2, 3, 2], "name": "Box" }, { "shape": [12.5, 4.5], "name": "Hot" }] }))
        .unwrap();
    h.run_steps(2);
    // From the selected measurement (selected by clicking its name, which opens its name to edit; Esc keeps it).
    h.get_by_label("Hot").click();
    h.run_steps(2);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().selected(), Some(1));
    h.get_by_label("+ Difference").click();
    h.run_steps(2);
    let (d, read) = {
        let doc = h.state().session().doc().unwrap();
        (doc.differences.clone(), doc.measurements[1].read(&doc.t).unwrap().max - doc.measurements[0].read(&doc.t).unwrap().max)
    };
    assert_eq!(d.len(), 1);
    assert!(h.query_by_label("Δ Hot − Box max").is_some());
    assert!(h.query_by_label(&format!("{read:+.1} °C")).is_some(), "the value, signed");
    // The box's minimum instead: picked from its list.
    h.get_by_label("What Hot − Box max takes of the second measurement").click();
    h.run_steps(2);
    h.get_all_by_label("min").last().unwrap().click();
    h.run_steps(3);
    assert!(h.query_by_label("Δ Hot − Box min").is_some());
    assert_eq!(h.state().session().doc().unwrap().differences[0].b.stat, planck_thermogram::difference::Stat::Min);
    // A spot has nothing to pick.
    assert!(h.query_by_label("What Hot − Box min takes of the first measurement").is_none());
    // Removed with its ✕.
    h.get_by_label("Remove the difference Hot − Box min").click();
    h.run_steps(2);
    assert!(h.state().session().doc().unwrap().differences.is_empty());
    assert!(h.query_by_label_contains("Δ ").is_none());
}

#[test]
fn the_size_line_takes_a_field_of_view_and_distance_and_rows_show_the_size() {
    // 16 × 10, no field of view or distance stored.
    let dir = temp_dir("size");
    let t = planck_thermogram::Thermogram::new(16, 10, vec![20.0; 160], planck_thermogram::SourceFormat::Tiff).unwrap();
    planck_thermogram::plain::write_tiff(&t, &dir.join("a.tiff")).unwrap();
    let mut h = harness(Start { file: Some(dir.join("a.tiff")), ..Start::default() });
    settle(&mut h);
    for card in ["image", "histogram"] {
        h.state_mut().command("ui.card", &json!({ "card": card, "on": false })).unwrap();
    }
    assert!(h.query_by_label("Field of view").is_none(), "no measurements, no size line");
    h.state_mut().command("measure.add", &json!({ "items": [{ "shape": [2, 2, 4, 2], "name": "Box" }] })).unwrap();
    h.run_steps(2);
    assert!(h.query_by_label("no size").is_some());
    // Typed: 90° at 2 m over 16 pixels, 25 cm a pixel.
    for (field, value) in [("Field of view", "90"), ("Object distance", "2")] {
        h.get_by_label(field).click();
        h.run_steps(1);
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
        h.get_by_label(field).type_text(value);
        h.key_press(Key::Enter);
        h.run_steps(2);
    }
    let size = h.state().session().doc().unwrap().size;
    assert_eq!((size.fov_deg, size.distance_m), (Some(90.0), Some(2.0)), "{}", h.state().session().status);
    assert!(h.query_by_label("1 px = 25.0 cm").is_some());
    // Back to the file's: none again.
    h.get_by_label("The file's field of view").click();
    h.run_steps(2);
    assert_eq!(h.state().session().doc().unwrap().size.fov_deg, None);
    assert!(h.query_by_label("no size").is_some());
    // A value past the fields' range, given otherwise, is shown as it is, not rewritten by being drawn.
    h.state_mut().command("size.set", &json!({ "fov": 179.995, "distance": 999_999.5 })).unwrap();
    h.run_steps(3);
    let size = h.state().session().doc().unwrap().size;
    assert_eq!((size.fov_deg, size.distance_m), (Some(179.995), Some(999_999.5)));
}

#[test]
fn a_spots_hover_text_gives_its_pixel_on_the_object() {
    // 16 × 10 at 21.5 °C, sized by hand: 90° at 2 m over 16 pixels, 25 cm a pixel.
    let dir = temp_dir("size-spot");
    let t = planck_thermogram::Thermogram::new(16, 10, vec![21.5; 160], planck_thermogram::SourceFormat::Tiff).unwrap();
    planck_thermogram::plain::write_tiff(&t, &dir.join("a.tiff")).unwrap();
    let mut h = harness_with(Start { file: Some(dir.join("a.tiff")), ..Start::default() }, |ctx| {
        ctx.global_style_mut(|s| s.interaction.tooltip_delay = 0.0);
    });
    settle(&mut h);
    for card in ["image", "histogram"] {
        h.state_mut().command("ui.card", &json!({ "card": card, "on": false })).unwrap();
    }
    h.state_mut().command("measure.add", &json!({ "items": [{ "shape": [5.5, 5.5], "name": "Hot" }] })).unwrap();
    h.state_mut().command("size.set", &json!({ "fov": 90, "distance": 2 })).unwrap();
    h.run_steps(2);
    h.get_by_label_contains("21.5").hover();
    h.run_steps(3);
    assert!(h.query_by_label_contains("on the object: one pixel 25.0 cm across").is_some());
}

#[test]
fn alarms_are_added_set_renamed_and_removed_in_the_measurements_card() {
    // 16 × 10, each pixel 20 °C + its column: Hot (column 12) at 32 °C, Box (columns 2 to 4) at 22 to 24 °C.
    let dir = temp_dir("alarms");
    #[allow(clippy::cast_precision_loss)]
    let celsius: Vec<f32> = (0..160).map(|i| 20.0 + (i % 16) as f32).collect();
    let t = planck_thermogram::Thermogram::new(16, 10, celsius, planck_thermogram::SourceFormat::Tiff).unwrap();
    planck_thermogram::plain::write_tiff(&t, &dir.join("a.tiff")).unwrap();
    let mut h = harness(Start { file: Some(dir.join("a.tiff")), ..Start::default() });
    settle(&mut h);
    for card in ["image", "histogram"] {
        h.state_mut().command("ui.card", &json!({ "card": card, "on": false })).unwrap();
    }
    assert!(h.get_by_label("+ Alarm").accesskit_node().is_disabled(), "nothing to check");
    h.get_by_role_and_label(Role::Tab, "Measure").click();
    h.run_steps(2);
    assert!(h.get_by_role_and_label(Role::Button, "Alarm").accesskit_node().is_disabled(), "on the ribbon too");
    h.state_mut()
        .command("measure.add", &json!({ "items": [{ "shape": [2, 2, 3, 2], "name": "Box" }, { "shape": [12.5, 4.5], "name": "Hot" }] }))
        .unwrap();
    h.run_steps(2);
    // Added above the hottest temperature: every measurement clear, no mark on any.
    h.get_by_label("+ Alarm").click();
    h.run_steps(2);
    let alarms = |h: &Harness<'_, App>| h.state().session().alarms();
    assert_eq!(alarms(&h).len(), 1, "{}", h.state().session().status);
    assert_eq!((alarms(&h)[0].0.name.as_str(), alarms(&h)[0].0.limit), ("T1", 36.0), "above the image's 35 °C");
    assert!(h.query_by_label("clear").is_some());
    assert_eq!(mark(&h, "Hot"), None);
    // The limit typed: Hot crosses it, and is marked in its row and on the colour bar's tick.
    h.get_by_label("The limit of T1").click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label("The limit of T1").type_text("30");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(alarms(&h)[0].0.limit, 30.0);
    assert!(h.query_by_label("1 crossed").is_some());
    assert_eq!(mark(&h, "Hot").as_deref(), Some("▲"));
    assert_eq!(mark(&h, "Box"), None);
    // Below instead, still of the maximum: Box's (24 °C) is under 30 °C, Hot's (32 °C) is not.
    h.get_by_label("Which side of the limit raises T1").click();
    h.run_steps(2);
    h.get_all_by_label("below").last().unwrap().click();
    h.run_steps(3);
    assert_eq!(alarms(&h)[0].0.when, planck_thermogram::threshold::When::Below);
    assert_eq!(alarms(&h)[0].0.of, planck_thermogram::difference::Stat::Max, "the statistic stays as it was");
    assert_eq!((mark(&h, "Box").as_deref(), mark(&h, "Hot")), (Some("▼"), None));
    // In kelvin, the side alone changed: the limit stays as it was, to the bit (22.1 °C there and back is not).
    h.state_mut().command("measure.setThreshold", &json!({ "index": 0, "below": 22.1 })).unwrap();
    h.state_mut().command("view.unit", &json!({ "unit": "k" })).unwrap();
    h.run_steps(2);
    h.get_by_label("Which side of the limit raises T1").click();
    h.run_steps(2);
    h.get_all_by_label("above").last().unwrap().click();
    h.run_steps(3);
    assert_eq!((alarms(&h)[0].0.when, alarms(&h)[0].0.limit), (planck_thermogram::threshold::When::Above, 22.1));
    h.state_mut().command("view.unit", &json!({ "unit": "c" })).unwrap();
    h.state_mut().command("measure.setThreshold", &json!({ "index": 0, "below": 30 })).unwrap();
    h.run_steps(2);
    // Renamed by clicking its name.
    h.get_by_label("T1").click();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label("The name of alarm 1").type_text("Cold pipe");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(alarms(&h)[0].0.name, "Cold pipe");
    // Its name being typed when its ✕ is clicked: removed, the name typed dropped.
    h.get_by_label("Cold pipe").click();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label("The name of alarm 1").type_text("Renamed");
    h.run_steps(1);
    h.get_by_label("Remove the alarm Cold pipe").click();
    h.run_steps(2);
    assert!(alarms(&h).is_empty(), "{}", h.state().session().status);
    assert_eq!(mark(&h, "Box"), None);
}

/// The mark a measurement's row shows for its alarms (▲, ▼ or ?), if any.
fn mark(h: &Harness<'_, App>, name: &str) -> Option<String> {
    let label = format!("Alarms of {name}");
    ["▲", "▼", "?"]
        .into_iter()
        .find(|m| h.query_all_by_label_contains(m).any(|n| n.accesskit_node().label().as_deref() == Some(label.as_str())))
        .map(str::to_owned)
}

#[test]
fn formulas_are_added_typed_into_and_removed_in_the_measurements_card() {
    // 16 × 10, each pixel 20 °C + its column.
    let dir = temp_dir("formulas");
    #[allow(clippy::cast_precision_loss)]
    let celsius: Vec<f32> = (0..160).map(|i| 20.0 + (i % 16) as f32).collect();
    let t = planck_thermogram::Thermogram::new(16, 10, celsius, planck_thermogram::SourceFormat::Tiff).unwrap();
    planck_thermogram::plain::write_tiff(&t, &dir.join("a.tiff")).unwrap();
    let mut h = harness(Start { file: Some(dir.join("a.tiff")), ..Start::default() });
    settle(&mut h);
    for card in ["image", "histogram"] {
        h.state_mut().command("ui.card", &json!({ "card": card, "on": false })).unwrap();
    }
    assert!(h.get_by_label("+ Formula").accesskit_node().is_disabled(), "nothing to work out a formula of");
    h.get_by_role_and_label(Role::Tab, "Measure").click();
    h.run_steps(2);
    assert!(h.get_by_role_and_label(Role::Button, "Formula").accesskit_node().is_disabled(), "on the ribbon too");
    h.state_mut()
        .command("measure.add", &json!({ "items": [{ "shape": [2, 2, 3, 2], "name": "Box" }, { "shape": [12.5, 4.5], "name": "Hot" }] }))
        .unwrap();
    h.run_steps(2);
    // Of the selected measurement.
    h.get_by_label("Hot").click();
    h.run_steps(2);
    h.key_press(Key::Escape);
    h.run_steps(2);
    h.get_by_label("+ Formula").click();
    h.run_steps(2);
    let formulas = |h: &Harness<'_, App>| h.state().session().formulas();
    assert_eq!(formulas(&h).iter().map(|f| (f.name.as_str(), f.text.as_str())).collect::<Vec<_>>(), [("F1", "Hot")]);
    assert_eq!(formulas(&h)[0].value, Some(32.0), "the spot's pixel, column 12");
    assert!(h.query_by_label("32").is_some(), "its value shown");
    // Typed: applied on Enter, with the names.
    let field = "The formula of formula 1";
    h.get_by_label(field).click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label(field).type_text("Hot - box.min");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(formulas(&h)[0].text, "Hot - Box.min");
    let value = formulas(&h)[0].value.unwrap();
    assert!(h.query_by_label(&planck_thermogram::formula::format_value(value)).is_some());
    // Refused: kept as typed, the formula as it was, the status saying why; Esc puts it back.
    h.get_by_label(field).click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label(field).type_text("Hot - Nobody");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(formulas(&h)[0].text, "Hot - Box.min");
    assert!(h.state().session().status.contains("no measurement, formula above or parameter named \"Nobody\""), "{}", h.state().session().status);
    assert_eq!(h.get_by_label(field).accesskit_node().value().as_deref(), Some("Hot - Nobody"));
    h.get_by_label(field).click();
    h.run_steps(1);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(h.get_by_label(field).accesskit_node().value().as_deref(), Some("Hot - Box.min"));
    // Renamed.
    let name = "The name of formula 1";
    h.get_by_label(name).click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label(name).type_text("Gap");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(formulas(&h)[0].name, "Gap");
    // What was typed and refused belongs to its formula: removed above it by command, it goes.
    h.state_mut().command("measure.addFormula", &json!({ "name": "Other", "formula": "Hot" })).unwrap();
    h.run_steps(2);
    let second = "The formula of formula 2";
    h.get_by_label(second).click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label(second).type_text("Nobody");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(h.get_by_label(second).accesskit_node().value().as_deref(), Some("Nobody"));
    // Another formula edited meanwhile: what Other holds as typed stays.
    h.get_by_label(name).click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label(name).type_text("Span");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(formulas(&h)[0].name, "Span");
    assert_eq!(h.get_by_label(second).accesskit_node().value().as_deref(), Some("Nobody"), "kept while Gap was renamed");
    // Other itself renamed: its text as typed follows it.
    let second_name = "The name of formula 2";
    h.get_by_label(second_name).click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label(second_name).type_text("Again");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(formulas(&h)[1].name, "Again");
    assert_eq!(h.get_by_label(second).accesskit_node().value().as_deref(), Some("Nobody"), "kept when renamed");
    // Renamed by command, only its case changed: still the same formula's.
    h.state_mut().command("measure.setFormula", &json!({ "index": 1, "of": "Again", "name": "again" })).unwrap();
    h.run_steps(2);
    assert_eq!(h.get_by_label(second).accesskit_node().value().as_deref(), Some("Nobody"), "kept, names ignoring case");
    // The one above removed by command: a text goes then (what it named may be gone); Other itself removed later.
    h.state_mut().command("measure.removeFormula", &json!({ "index": 0 })).unwrap();
    h.run_steps(2);
    assert_eq!(h.get_by_label(field).accesskit_node().value().as_deref(), Some("Hot"), "Other's own text: what was typed went");
    h.state_mut().command("measure.addFormula", &json!({ "name": "Gap", "formula": "Hot - Box.min" })).unwrap();
    h.state_mut().command("measure.removeFormula", &json!({ "index": 0 })).unwrap();
    h.run_steps(2);
    assert_eq!(h.get_by_label(field).accesskit_node().value().as_deref(), Some("Hot - Box.min"), "Gap's own text");
    // Removed with its ✕.
    h.get_by_label("Remove the formula Gap").click();
    h.run_steps(2);
    assert!(formulas(&h).is_empty());
    assert!(h.query_by_label(field).is_none());
}

/// What is typed into a formula and refused never comes to mean something else: a text goes when a measurement or
/// formula goes, and what was typed for a removed formula never passes to another given its name.
#[test]
fn formula_text_as_typed_never_changes_meaning() {
    let dir = temp_dir("formula-drafts");
    let t = planck_thermogram::Thermogram::new(16, 10, vec![20.0; 160], planck_thermogram::SourceFormat::Tiff).unwrap();
    planck_thermogram::plain::write_tiff(&t, &dir.join("a.tiff")).unwrap();
    let mut h = harness(Start { file: Some(dir.join("a.tiff")), ..Start::default() });
    settle(&mut h);
    for card in ["image", "histogram"] {
        h.state_mut().command("ui.card", &json!({ "card": card, "on": false })).unwrap();
    }
    h.state_mut().command("measure.add", &json!({ "items": [{ "shape": [2, 2], "name": "Spot" }] })).unwrap();
    for (name, text) in [("A", "10"), ("B", "20"), ("C", "30"), ("D", "1")] {
        h.state_mut().command("measure.addFormula", &json!({ "name": name, "formula": text })).unwrap();
    }
    h.run_steps(2);
    // Formula k's name or formula field (counted from 1, as labelled): typed into, applied, refused and kept.
    let label = |what: &str, k: usize| format!("The {what} of formula {k}");
    let refuse = |h: &mut Harness<'_, App>, what: &str, k: usize, text: &str| {
        h.get_by_label(&label(what, k)).click();
        h.run_steps(1);
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
        h.get_by_label(&label(what, k)).type_text(text);
        h.key_press(Key::Enter);
        h.run_steps(2);
        assert_eq!(h.get_by_label(&label(what, k)).accesskit_node().value().as_deref(), Some(text), "kept, refused");
    };
    let shown = |h: &Harness<'_, App>, what: &str, k: usize| h.get_by_label(&label(what, k)).accesskit_node().value();
    refuse(&mut h, "formula", 4, "f[1] + Nobody");
    refuse(&mut h, "formula", 3, "A + Nobody");
    refuse(&mut h, "name", 3, "D");
    // One added comes last and moves nothing: all kept.
    h.state_mut().command("measure.addFormula", &json!({ "name": "E", "formula": "2" })).unwrap();
    h.run_steps(2);
    assert_eq!(shown(&h, "formula", 4).as_deref(), Some("f[1] + Nobody"));
    assert_eq!(shown(&h, "formula", 3).as_deref(), Some("A + Nobody"));
    assert_eq!(shown(&h, "name", 3).as_deref(), Some("D"));
    // A removed: what the texts named may be gone or another in its place (f[1] is C now, and A may be given
    // anew), so both go; C's name as typed has nothing to name and moves up with it.
    h.state_mut().command("measure.removeFormula", &json!({ "index": 0, "of": "A" })).unwrap();
    h.run_steps(2);
    assert_eq!(shown(&h, "formula", 3).as_deref(), Some("1"), "D's own text");
    assert_eq!(shown(&h, "formula", 2).as_deref(), Some("30"), "C's own text");
    assert_eq!(shown(&h, "name", 2).as_deref(), Some("D"), "C's name as typed, moved up with it");
    // C removed, then B given C's name before a frame is drawn: C's name as typed doesn't pass to it.
    h.state_mut().command("measure.removeFormula", &json!({ "index": 1, "of": "C" })).unwrap();
    h.state_mut().command("measure.setFormula", &json!({ "index": 0, "of": "B", "name": "C" })).unwrap();
    h.run_steps(2);
    assert_eq!(shown(&h, "name", 1).as_deref(), Some("C"), "the renamed B's own name");
    // Renames of others leave a text as typed: nothing it named went.
    refuse(&mut h, "formula", 2, "f[0] + Nobody");
    h.state_mut().command("measure.setFormula", &json!({ "index": 0, "of": "C", "name": "Cee" })).unwrap();
    h.state_mut().command("measure.rename", &json!({ "index": 0, "to": "Hot" })).unwrap();
    h.run_steps(2);
    assert_eq!(shown(&h, "formula", 2).as_deref(), Some("f[0] + Nobody"), "kept through renames");
    // A measurement removed: the text goes.
    h.state_mut().command("measure.remove", &json!({ "index": 0 })).unwrap();
    h.run_steps(2);
    assert_eq!(shown(&h, "formula", 2).as_deref(), Some("1"), "D's own text: what was typed went with a measurement");
}

#[test]
fn the_histogram_card_shows_the_selected_measurement_or_the_image() {
    // 16 × 10, each pixel 20 °C + its column.
    let dir = temp_dir("histogram");
    #[allow(clippy::cast_precision_loss)]
    let celsius: Vec<f32> = (0..160).map(|i| 20.0 + (i % 16) as f32).collect();
    let t = planck_thermogram::Thermogram::new(16, 10, celsius, planck_thermogram::SourceFormat::Tiff).unwrap();
    planck_thermogram::plain::write_tiff(&t, &dir.join("a.tiff")).unwrap();
    let mut h = harness(Start { file: Some(dir.join("a.tiff")), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("ui.card", &json!({ "card": "image", "on": false })).unwrap();
    h.state_mut()
        .command("measure.add", &json!({ "items": [{ "shape": [2, 2, 3, 2], "name": "Box" }, { "shape": [8.5, 4.5], "name": "Dot" }] }))
        .unwrap();
    h.run_steps(2);
    // Nothing selected: the whole image's, every pixel.
    assert!(h.query_by_label("Histogram of Image").is_some());
    assert!(h.query_by_label_contains(&format!("Image · {} pixels", t.width() * t.height())).is_some());
    // The box selected: its six pixels.
    h.get_by_label("Box").click();
    h.run_steps(2);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().selected(), Some(0));
    assert!(h.query_by_label("Histogram of Box").is_some());
    let d = h.state().session().doc().unwrap();
    let read = d.measurements[0].read(&d.t).unwrap().pixels;
    assert!(h.query_by_label_contains(&format!("Box · {read} pixels")).is_some());
    // Its bars: hovering the middle one shows its range and count (23 °C twice: column 3 of two rows).
    // Inside the middle bar (the 17th of 32), clear of its edges.
    let chart = h.get_by_label("Histogram of Box").rect();
    h.hover_at(egui::pos2(chart.left() + chart.width() * 16.5 / 32.0, chart.top() + 20.0));
    h.run_steps(8);
    assert!(h.query_by_label_contains("2 pixels").is_some(), "the middle bar's count on hover");
    // A spot's is one temperature: the image's is shown.
    h.get_by_label("Dot").click();
    h.run_steps(2);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(h.query_by_label("Histogram of Image").is_some());
    // Hidden from the View tab, it isn't there.
    h.state_mut().command("ui.card", &json!({ "card": "histogram", "on": false })).unwrap();
    h.run_steps(2);
    assert!(h.query_by_label_contains("Histogram of").is_none());
}

#[test]
fn a_clicked_measurement_is_selected_for_the_ribbon() {
    let dir = temp_dir("select");
    png16(&dir.join("a.png"), 20.0);
    let mut h = harness(Start { file: Some(dir.join("a.png")), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("measure.addSpot", &json!(null)).unwrap();
    h.state_mut().command("measure.addSpot", &json!(null)).unwrap();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Tab, "Measure").click();
    h.run_steps(2);
    assert!(h.get_by_role_and_label(Role::Button, "Remove").accesskit_node().is_disabled());
    // Clicking a name in the inspector selects it (and starts renaming it); Esc keeps the name.
    let names: Vec<String> = h.state().session().doc().unwrap().measurements.iter().map(|m| m.display_label()).collect();
    h.get_by_label(&names[1]).click();
    h.run_steps(2);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().selected(), Some(1));
    h.get_by_role_and_label(Role::Button, "Remove").click();
    h.run_steps(2);
    let doc = h.state().session().doc().unwrap();
    assert_eq!(doc.measurements.iter().map(|m| m.display_label()).collect::<Vec<_>>(), names[..1]);
    assert_eq!(h.state().selected(), None);
}

#[test]
fn zoom_commands_change_the_zoom() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), mode: Mode::Overlay, ..Start::default() });
    settle(&mut h);
    // The zoom in the status bar, in per cent.
    let zoom = |h: &Harness<'_, App>| -> f32 {
        let texts: Vec<String> =
            h.query_all_by_label_contains(" %").filter_map(|n| n.value().or_else(|| n.accesskit_node().label().map(|l| l.to_string()))).collect();
        let [one] = texts.as_slice() else { panic!("{texts:?}") };
        one.trim_end_matches(" %").parse().unwrap()
    };
    let fit = zoom(&h);
    let step = |h: &mut Harness<'_, App>, id: &str| {
        h.state_mut().command(id, &json!(null)).unwrap();
        h.run_steps(2);
        zoom(h)
    };
    let bigger = step(&mut h, "ui.zoomIn");
    assert!(bigger > fit);
    assert!((step(&mut h, "ui.zoomOut") - fit).abs() <= 1.0, "zoom out undoes zoom in");
    assert_eq!(step(&mut h, "ui.zoom100"), 100.0);
    assert_eq!(step(&mut h, "ui.fit"), fit);
    // The keys do the same, but not while a name is typed.
    h.key_press(Key::Plus);
    h.run_steps(2);
    assert!(zoom(&h) > fit);
    h.key_press(Key::Num1);
    h.run_steps(2);
    assert_eq!(zoom(&h), 100.0);
    h.key_press(Key::Minus);
    h.run_steps(2);
    assert!(zoom(&h) < 100.0);
    let before = zoom(&h);
    h.state_mut().command("measure.addSpot", &json!(null)).unwrap();
    h.run_steps(2);
    // Selected (Esc leaves the name field the click opened), then F2 opens it again.
    let name = h.state().session().doc().unwrap().measurements[0].display_label();
    h.get_by_label(&name).click();
    h.run_steps(2);
    h.key_press(Key::Escape);
    h.run_steps(2);
    let fields = |h: &Harness<'_, App>| h.query_all_by_role(Role::TextInput).count();
    assert_eq!(fields(&h), 0);
    h.key_press(Key::F2);
    h.run_steps(3);
    assert_eq!(fields(&h), 1, "F2 opens the name field");
    h.key_press(Key::Plus);
    h.run_steps(2);
    assert_eq!(zoom(&h), before, "typing + into the name field doesn't zoom");
}

#[test]
fn removing_a_measurement_keeps_the_selection_and_a_name_being_typed_on_theirs() {
    let dir = temp_dir("remove");
    png16(&dir.join("a.png"), 20.0);
    let mut h = harness(Start { file: Some(dir.join("a.png")), ..Start::default() });
    settle(&mut h);
    for _ in 0..3 {
        h.state_mut().command("measure.addSpot", &json!(null)).unwrap();
    }
    h.run_steps(2);
    let names: Vec<String> = h.state().session().doc().unwrap().measurements.iter().map(|m| m.display_label()).collect();
    // The last is selected and being renamed; the first goes, by name, as a script would do it.
    h.get_by_label(&names[2]).click();
    h.run_steps(2);
    h.event(egui::Event::Text("x".to_owned()));
    h.run_steps(2);
    h.state_mut().command("measure.remove", &json!({ "name": names[0] })).unwrap();
    h.run_steps(2);
    assert_eq!(h.state().selected(), Some(1));
    h.key_press(Key::Enter);
    h.run_steps(2);
    let now: Vec<String> = h.state().session().doc().unwrap().measurements.iter().map(|m| m.display_label()).collect();
    assert_eq!(now, [names[1].clone(), "x".to_owned()]);
    // Removing the selected one ends the selection.
    h.state_mut().command("measure.remove", &json!({ "index": 1 })).unwrap();
    h.run_steps(2);
    assert_eq!(h.state().selected(), None);
}

/// A press and release of the primary button at `at`, with nothing in between.
fn click_at(h: &mut Harness<'_, App>, at: egui::Pos2) {
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
    }
}

/// The tool pane's width: the canvas begins after it.
const TOOL_PANE: f32 = 40.0;

#[test]
fn a_click_on_the_image_selects_the_measurement_under_it() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("measure.add", &json!({ "items": [{ "shape": [40, 30], "name": "Mid" }] })).unwrap();
    // The canvas reaches down to the status bar (its centre is worked out from the window's edges).
    h.state_mut().command("ui.strip", &json!({ "on": false })).unwrap();
    h.run_steps(2);
    // The spot sits in the middle of the fitted picture, the canvas's centre.
    let pane = h.get_by_label("Image").rect();
    let canvas_mid = egui::pos2((TOOL_PANE + pane.left() - 12.0) / 2.0, 0.0);
    let ribbon_bottom = h.get_by_role_and_label(Role::Button, "Fit").rect().bottom() + 20.0;
    let status_top = 800.0 - 26.0;
    let at = egui::pos2(canvas_mid.x, (ribbon_bottom + status_top) / 2.0);
    let n = h.state().session().doc().unwrap().measurements.len();
    let spot = n - 1;
    let mut found = None;
    // Within a few points of the centre: the crosshair is grabbed within 10.
    for dy in [-6.0, -3.0, 0.0, 3.0, 6.0] {
        click_at(&mut h, at + egui::vec2(0.0, dy));
        h.run_steps(2);
        if h.state().selected() == Some(spot) {
            found = Some(dy);
            break;
        }
    }
    assert!(found.is_some(), "no click near {at:?} selected the spot");
    // A click on empty canvas clears it.
    click_at(&mut h, egui::pos2(TOOL_PANE + 20.0, status_top - 10.0));
    h.run_steps(2);
    assert_eq!(h.state().selected(), None);
}

#[test]
fn esc_closes_the_shortcuts_window_and_fit_to_image_toggles() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    h.key_press(Key::F1);
    h.run_steps(2);
    assert!(h.state().shortcuts_shown());
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(!h.state().shortcuts_shown());
    // Fit to image off keeps the range where it was.
    let fitted = h.state().session().view().range;
    assert!(h.state().session().view().auto_range);
    h.get_by_role_and_label(Role::Button, "Fit to image").click();
    h.run_steps(2);
    assert!(!h.state().session().view().auto_range);
    assert_eq!(h.state().session().view().range, fitted);
    h.get_by_role_and_label(Role::Button, "Fit to image").click();
    h.run_steps(2);
    assert!(h.state().session().view().auto_range);
}

#[test]
fn fit_to_climate_runs_from_the_outside_air_to_the_inside_air_on_the_ribbon_and_the_scale() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    let range = |h: &Harness<'_, App>| {
        let v = h.state().session().view();
        (v.range, v.climate_range)
    };
    // Without both air temperatures: off on the ribbon, not on the scale.
    assert!(h.get_by_role_and_label(Role::Button, "Fit to climate").accesskit_node().is_disabled());
    assert!(h.query_by_label("Colour scale fit to climate").is_none());
    h.state_mut().command("climate.set", &json!({ "air": 20, "humidity": 50, "outside": -5 })).unwrap();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Fit to climate").click();
    h.run_steps(2);
    assert_eq!(range(&h), ((-5.0, 20.0), true));
    h.state_mut().command("climate.set", &json!({ "air": 21, "humidity": 50, "outside": 0 })).unwrap();
    h.run_steps(2);
    assert_eq!(range(&h), ((0.0, 21.0), true));
    // Off again on the scale: the range stays; on again there, and Fit to image ends it.
    h.get_by_label("Colour scale fit to climate").click();
    h.run_steps(2);
    assert_eq!(range(&h), ((0.0, 21.0), false));
    h.state_mut().command("range.set", &json!({ "low": 5, "high": 9 })).unwrap();
    h.get_by_label("Colour scale fit to climate").click();
    h.run_steps(2);
    assert_eq!(range(&h), ((0.0, 21.0), true));
    h.get_by_role_and_label(Role::Button, "Fit to image").click();
    h.run_steps(2);
    assert!(!h.state().session().view().climate_range);
    assert!(h.state().session().view().auto_range);
}

#[test]
fn every_icon_draws_something_in_both_themes() {
    use planck_ui_egui::icons::{self, Icon, IconColors};
    let ctx = egui::Context::default();
    for icon in Icon::ALL {
        for colors in [IconColors::of(Theme::Dark), IconColors::of(Theme::Light), IconColors::of(Theme::Light).disabled()] {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let rect = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(32.0, 32.0));
                icons::paint(ui.painter(), rect, icon, colors);
            });
            let shapes = out.shapes.iter().filter(|s| !matches!(s.shape, egui::Shape::Noop)).count();
            assert!(shapes >= 1, "{icon:?} draws nothing");
            out.textures_delta.clear();
        }
    }
}

#[test]
fn a_narrow_window_keeps_the_picture_and_scrolls_the_ribbon() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    let zoom_in = |h: &Harness<'_, App>| h.get_by_role_and_label(Role::Button, "Zoom in").rect();
    assert!(zoom_in(&h).right() <= 1200.0);
    // Narrowed while running: the inspector gives way to the picture, the ribbon runs past the edge.
    h.set_size(egui::vec2(640.0, 480.0));
    h.run_steps(3);
    let pane = h.get_by_label("Image").rect();
    assert!(pane.left() >= 640.0 * 0.5 - 20.0, "the inspector takes {pane:?}");
    let hidden = zoom_in(&h);
    assert!(hidden.left() > 640.0, "{hidden:?}");
    // The wheel over the ribbon scrolls it until the control is in view.
    for _ in 0..20 {
        h.event(egui::Event::PointerMoved(egui::pos2(300.0, 100.0)));
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(2);
    }
    let shown = zoom_in(&h);
    assert!(shown.right() <= 640.0 && shown.left() >= 0.0, "{shown:?}");
    h.get_by_role_and_label(Role::Button, "Zoom in").click();
    h.run_steps(2);
    // Dragging the inspector's edge: never past half the window.
    h.set_size(egui::vec2(1200.0, 800.0));
    h.run_steps(3);
    // Just left of the pane's edge (320 points from the right at this width), on the canvas side.
    let edge = 1200.0 - 320.0 - 2.0;
    h.hover_at(egui::pos2(edge, 400.0));
    h.run_steps(1);
    h.drag_at(egui::pos2(edge, 400.0));
    h.run_steps(1);
    for x in [edge - 100.0, edge - 300.0, 100.0] {
        h.hover_at(egui::pos2(x, 400.0));
        h.run_steps(1);
    }
    h.drop_at(egui::pos2(100.0, 400.0));
    h.run_steps(3);
    let pane = h.get_by_label("Image").rect();
    assert!(pane.left() < edge - 100.0 && pane.left() >= 600.0, "{edge} → {pane:?}");
    // A long file name leaves the chevron in view.
    let dir = temp_dir("narrow");
    let long = dir.join(format!("{}.png", "a-very-long-file-name".repeat(8)));
    png16(&long, 20.0);
    h.state_mut().open_path(&long);
    h.set_size(egui::vec2(640.0, 480.0));
    settle(&mut h);
    let chevron = h.get_by_role_and_label(Role::Button, "Minimise the ribbon").rect();
    assert!(chevron.right() <= 640.0, "{chevron:?}");
    // Wider again: the ribbon fits.
    h.set_size(egui::vec2(1600.0, 900.0));
    h.run_steps(3);
    assert!(zoom_in(&h).right() <= 1600.0);
}

#[test]
fn one_to_one_fit_and_held_keys_do_what_they_say() {
    // An 8 × 6 picture fits at far more than 1:1, below the smallest zoom a step reaches.
    let dir = temp_dir("one");
    png16(&dir.join("a.png"), 20.0);
    let mut h = harness(Start { file: Some(dir.join("a.png")), ..Start::default() });
    settle(&mut h);
    let zoom = |h: &Harness<'_, App>| -> String {
        h.query_all_by_label_contains(" %").filter_map(|n| n.value().or_else(|| n.accesskit_node().label().map(|l| l.to_string()))).collect()
    };
    let fit = zoom(&h);
    h.state_mut().command("ui.zoom100", &json!(null)).unwrap();
    h.run_steps(2);
    assert_eq!(zoom(&h), "100 %");
    // Already below the smallest step: zooming out stays (it never enlarges).
    h.state_mut().command("ui.zoomOut", &json!(null)).unwrap();
    h.run_steps(2);
    assert_eq!(zoom(&h), "100 %");
    // Zoom in then Fit before a frame is drawn: Fit wins.
    h.state_mut().command("ui.zoomIn", &json!(null)).unwrap();
    h.state_mut().command("ui.fit", &json!(null)).unwrap();
    h.run_steps(2);
    assert_eq!(zoom(&h), fit);
    // A held Ctrl+F1 toggles once.
    let press = |repeat: bool| egui::Event::Key { key: Key::F1, physical_key: None, pressed: true, repeat, modifiers: egui::Modifiers::COMMAND };
    h.event(press(false));
    h.event(press(true));
    h.event(press(true));
    h.run_steps(2);
    assert!(h.state().ribbon_minimized());
}

#[test]
fn a_removal_by_a_whole_float_index_keeps_the_selection_on_its_measurement() {
    let dir = temp_dir("float");
    png16(&dir.join("a.png"), 20.0);
    let mut h = harness(Start { file: Some(dir.join("a.png")), ..Start::default() });
    settle(&mut h);
    for _ in 0..3 {
        h.state_mut().command("measure.addSpot", &json!(null)).unwrap();
    }
    h.run_steps(2);
    let names: Vec<String> = h.state().session().doc().unwrap().measurements.iter().map(|m| m.display_label()).collect();
    h.get_by_label(&names[2]).click();
    h.run_steps(2);
    h.key_press(Key::Escape);
    h.run_steps(2);
    h.state_mut().command("measure.remove", &json!({ "index": 0.0 })).unwrap();
    h.run_steps(2);
    let sel = h.state().selected().unwrap();
    assert_eq!(h.state().session().doc().unwrap().measurements[sel].display_label(), names[2]);
}

#[test]
fn palette_unit_and_hidden_cards_are_kept_for_the_next_start() {
    let dir = temp_dir("keep");
    let prefs = dir.join("prefs.json");
    png16(&dir.join("a.png"), 20.0);
    let start = || Start { file: Some(dir.join("a.png")), prefs: Some(prefs.clone()), ..Start::default() };
    let mut h = harness(start());
    settle(&mut h);
    assert_eq!(h.state().session().view().palette, planck_thermogram::Palette::Camera);
    h.state_mut().command("view.palette", &json!({"palette": "turbo"})).unwrap();
    h.state_mut().command("view.unit", &json!({"unit": "f"})).unwrap();
    h.state_mut().command("ui.card", &json!({"card": "image", "on": false})).unwrap();
    h.run_steps(2);
    assert!(h.query_by_label("Image").is_none(), "the Image card is hidden");
    let mut h = harness(start());
    settle(&mut h);
    let view = *h.state().session().view();
    assert_eq!((view.palette, view.unit), (planck_thermogram::Palette::Turbo, planck_thermogram::Unit::Fahrenheit));
    assert!(h.query_by_label("Image").is_none());
    assert!(h.query_by_label("Measurements").is_some());
    // Hiding is a toggle too.
    h.state_mut().command("ui.card", &json!({"card": "measurements"})).unwrap();
    h.state_mut().command("measure.addSpot", &json!(null)).unwrap();
    h.run_steps(2);
    assert!(h.query_by_label("Measurements").is_none());
    // A palette given for the run wins, and isn't saved.
    let mut h = harness(Start { palette: Some(planck_thermogram::Palette::Inferno), ..start() });
    settle(&mut h);
    assert_eq!(h.state().session().view().palette, planck_thermogram::Palette::Inferno);
    assert!(std::fs::read_to_string(&prefs).unwrap().contains("turbo"));
}

#[test]
fn a_peek_opens_over_the_picture() {
    let dir = temp_dir("peek");
    png16(&dir.join("a.png"), 20.0);
    let mut h = harness(Start { file: Some(dir.join("a.png")), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("ui.ribbon", &json!({"on": true})).unwrap();
    h.run_steps(2);
    let before = h.get_by_label("Image").rect();
    h.get_by_role_and_label(Role::Tab, "Measure").click();
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::Button, "Parameters").is_some(), "the ribbon shows");
    assert_eq!(h.get_by_label("Image").rect(), before, "nothing below it moved");
    // A click on the peek's empty part, over the picture, reaches neither the picture nor closes it.
    h.state_mut().command("measure.add", &json!({ "items": [{ "shape": [4, 3] }] })).unwrap();
    h.run_steps(2);
    // Below the Parameters button, on its group's caption, which does nothing (just under the button: the tab may fit
    // the window, with no scroll bar below the captions).
    let spot = h.get_by_role_and_label(Role::Button, "Parameters").rect();
    click_at(&mut h, egui::pos2(spot.center().x, spot.bottom() + 12.0));
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::Button, "Parameters").is_some(), "still open");
    assert_eq!(h.state().session().doc().unwrap().measurements.len(), 1);
    h.get_by_role_and_label(Role::Button, "Hot spots").click();
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::Button, "Parameters").is_none(), "an action ends the peek");
    // A click on the picture below closes a peek too.
    h.get_by_role_and_label(Role::Tab, "Measure").click();
    h.run_steps(2);
    click_at(&mut h, egui::pos2(300.0, 600.0));
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::Button, "Parameters").is_none());
}

#[test]
fn the_zoom_shown_counts_the_image_pixels_whatever_the_edges() {
    let dir = temp_dir("zoomedges");
    let mut h = harness(Start { file: Some(radiometric(&dir)), ..Start::default() });
    settle(&mut h);
    // The zoom in the status bar (the edges field shows a per cent too).
    let zoom = |h: &Harness<'_, App>| -> f32 {
        let t: Vec<String> = h
            .query_all_by_label_contains(" %")
            .filter(|n| n.rect().top() > 800.0 - 30.0)
            .filter_map(|n| n.value().or_else(|| n.accesskit_node().label().map(|l| l.to_string())))
            .collect();
        let [one] = t.as_slice() else { panic!("{t:?}") };
        one.trim_end_matches(" %").parse().unwrap()
    };
    h.get_by_role_and_label(Role::Tab, "Photo").click();
    h.run_steps(2);
    let plain = zoom(&h);
    h.state_mut().command("view.edges", &json!({"percent": 50})).unwrap();
    settle(&mut h);
    assert!((zoom(&h) - plain).abs() <= 1.0, "{} vs {plain}", zoom(&h));
    h.state_mut().command("ui.zoom100", &json!(null)).unwrap();
    h.run_steps(2);
    assert_eq!(zoom(&h), 100.0);
}

#[test]
fn a_disabled_ribbon_button_takes_the_keyboard() {
    let mut h = harness(Start::default());
    h.run_steps(2);
    h.get_by_role_and_label(Role::Tab, "Measure").click();
    h.run_steps(2);
    let mut reached = false;
    for _ in 0..60 {
        h.key_press(Key::Tab);
        h.run_steps(1);
        if h.get_by_role_and_label(Role::Button, "Difference").is_focused() {
            reached = true;
            break;
        }
    }
    assert!(reached, "Tab never reached the disabled Difference button");
    // Its reason is there for a screen reader.
    assert_eq!(h.get_by_role_and_label(Role::Button, "Difference").accesskit_node().description().as_deref(), Some("Open a thermogram first"));
}

#[test]
fn a_click_counts_on_an_outline_not_inside_or_beside_it() {
    use planck_ui_egui::hit;
    let r = egui::Rect::from_center_size(egui::Pos2::ZERO, egui::vec2(400.0, 20.0));
    assert!(hit::ellipse_distance(egui::pos2(200.0, 0.0), r) < 1.0);
    assert!(hit::ellipse_distance(egui::pos2(0.0, 10.0), r) < 1.0);
    // Far beside a long, flat ellipse: far, whatever its proportions.
    assert!((hit::ellipse_distance(egui::pos2(300.0, 0.0), r) - 100.0).abs() < 1.0);
    // Its middle is 10 points from the outline.
    assert!((hit::ellipse_distance(egui::Pos2::ZERO, r) - 10.0).abs() < 0.5);
    let (a, b) = (egui::pos2(0.0, 0.0), egui::pos2(100.0, 0.0));
    assert_eq!(hit::segment_distance(egui::pos2(50.0, 7.0), a, b), 7.0);
    assert_eq!(hit::segment_distance(egui::pos2(103.0, 4.0), a, b), 5.0);
}

#[test]
fn ribbon_labels_keep_to_one_line() {
    let mut h = harness(Start::default());
    h.run_steps(2);
    h.get_by_role_and_label(Role::Tab, "View").click();
    h.run_steps(2);
    // A checkbox's label in a group is not wrapped into a column of letters: the checkboxes stay within the height
    // of the big button in the group beside them, and are wider than tall.
    let big = h.get_by_role_and_label(Role::Button, "Inspector").rect();
    for card in ["Image", "Measurements", "Parameters", "Camera", "Notes"] {
        let r = h.get_by_role_and_label(Role::CheckBox, card).rect();
        assert!(r.top() >= big.top() - 1.0 && r.bottom() <= big.bottom() + 1.0, "{card}: {r:?} beside {big:?}");
        assert!(r.width() > r.height(), "{card}: {r:?}");
    }
}

#[test]
fn a_card_asked_for_shows_and_cards_this_planck_does_not_know_are_kept() {
    let dir = temp_dir("cards");
    let prefs = dir.join("prefs.json");
    std::fs::write(&prefs, r#"{"hiddenCards": ["Parameters", "Histogram"]}"#).unwrap();
    let mut h = harness(Start { file: Some(radiometric(&dir)), prefs: Some(prefs.clone()), ..Start::default() });
    settle(&mut h);
    // On the Home tab only the card is called Parameters.
    assert_eq!(h.query_all_by_label("Parameters").count(), 0);
    h.state_mut().command("ui.parameters", &json!(null)).unwrap();
    h.run_steps(4);
    assert_eq!(h.query_all_by_label("Parameters").count(), 1, "shown, and it stays");
    h.state_mut().command("ui.card", &json!({"card": "camera", "on": false})).unwrap();
    let back: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&prefs).unwrap()).unwrap();
    assert_eq!(back["hiddenCards"], json!(["Histogram", "Camera"]));
    // A file that can't be read isn't taken as holding a choice: asking for a card reports it.
    std::fs::write(&prefs, vec![b' '; 128 * 1024]).unwrap();
    assert!(h.state_mut().command("ui.card", &json!({"card": "camera", "on": true})).is_err());
}

#[test]
fn starting_writes_no_settings() {
    let dir = temp_dir("nowrite");
    let prefs = dir.join("prefs.json");
    png16(&dir.join("a.png"), 20.0);
    let mut h = harness(Start { file: Some(dir.join("a.png")), prefs: Some(prefs.clone()), ..Start::default() });
    settle(&mut h);
    assert!(!prefs.exists(), "the camera palette and °C are defaults, not choices");
}

#[test]
fn card_choices_save_one_card_at_a_time_and_retry_after_a_failed_save() {
    let dir = temp_dir("cardsave");
    let prefs = dir.join("prefs.json");
    let start = || Start { prefs: Some(prefs.clone()), ..Start::default() };
    // Two windows: each one's choice is kept.
    let mut a = harness(start());
    let mut b = harness(start());
    a.state_mut().command("ui.card", &json!({"card": "image", "on": false})).unwrap();
    b.state_mut().command("ui.card", &json!({"card": "camera", "on": false})).unwrap();
    let saved = || -> serde_json::Value {
        serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&prefs).unwrap()).unwrap()["hiddenCards"].clone()
    };
    assert_eq!(saved(), json!(["Image", "Camera"]));
    // The file can't be written (a folder in its place): the choice holds for this run and is saved when asked
    // again once it can be.
    std::fs::remove_file(&prefs).unwrap();
    std::fs::create_dir(&prefs).unwrap();
    assert!(a.state_mut().command("ui.card", &json!({"card": "notes", "on": false})).is_err());
    a.get_by_role_and_label(Role::Tab, "View").click();
    a.run_steps(2);
    assert_eq!(a.get_by_role_and_label(Role::CheckBox, "Notes").accesskit_node().toggled(), Some(egui::accesskit::Toggled::False));
    std::fs::remove_dir(&prefs).unwrap();
    a.state_mut().command("ui.card", &json!({"card": "notes", "on": false})).unwrap();
    assert_eq!(saved(), json!(["Notes"]));
}

#[test]
fn a_card_asked_for_shows_even_when_the_choice_cannot_be_saved() {
    let dir = temp_dir("cardfail");
    let prefs = dir.join("prefs.json");
    std::fs::write(&prefs, r#"{"hiddenCards": ["Parameters"], "inspector": false}"#).unwrap();
    let mut h = harness(Start { file: Some(radiometric(&dir)), prefs: Some(prefs.clone()), ..Start::default() });
    settle(&mut h);
    std::fs::remove_file(&prefs).unwrap();
    std::fs::create_dir(&prefs).unwrap();
    assert!(h.state_mut().command("ui.parameters", &json!(null)).is_err(), "the failed save is reported");
    h.run_steps(4);
    assert_eq!(h.query_all_by_label("Parameters").count(), 1, "the inspector and its Parameters card show");
    // A palette is shown but reported as not saved.
    let e = h.state_mut().command("view.palette", &json!({"palette": "turbo"})).unwrap_err();
    assert!(e.contains("not saved"), "{e}");
    // Once the file can be written, asking again saves what failed, and the palette with the next setting.
    std::fs::remove_dir(&prefs).unwrap();
    h.state_mut().command("ui.parameters", &json!(null)).unwrap();
    let back: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&prefs).unwrap()).unwrap();
    assert_eq!(back, json!({"inspector": true, "palette": "turbo"}), "Parameters shown: nothing hidden to save");
}

#[test]
fn a_card_checkbox_ends_a_peek() {
    let mut h = harness(Start::default());
    h.run_steps(2);
    h.state_mut().command("ui.ribbon", &json!({"on": true})).unwrap();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Tab, "View").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::CheckBox, "Camera").click();
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::CheckBox, "Camera").is_none(), "the peek closed");
}

#[test]
fn asking_for_a_shown_card_leaves_another_windows_choices_alone() {
    let dir = temp_dir("otherwindow");
    let prefs = dir.join("prefs.json");
    let mut h = harness(Start { file: Some(radiometric(&dir)), prefs: Some(prefs.clone()), ..Start::default() });
    settle(&mut h);
    // Another window closed the inspector and hid Parameters; this one shows both.
    std::fs::write(&prefs, r#"{"inspector": false, "hiddenCards": ["Parameters"]}"#).unwrap();
    h.state_mut().command("ui.parameters", &json!(null)).unwrap();
    let back: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&prefs).unwrap()).unwrap();
    assert_eq!(back, json!({"inspector": false, "hiddenCards": ["Parameters"]}));
}

#[test]
fn a_failed_choice_does_not_overwrite_a_newer_one_from_another_window() {
    let dir = temp_dir("superseded");
    let prefs = dir.join("prefs.json");
    let mut a = harness(Start { prefs: Some(prefs.clone()), ..Start::default() });
    // This window's palette can't be saved (a folder in the file's place)…
    std::fs::create_dir(&prefs).unwrap();
    assert!(a.state_mut().command("view.palette", &json!({"palette": "turbo"})).is_err());
    std::fs::remove_dir(&prefs).unwrap();
    // …another window then saves its own…
    std::fs::write(&prefs, r#"{"palette": "inferno"}"#).unwrap();
    // …and this window's next setting leaves it.
    a.state_mut().command("ui.theme", &json!({"mode": "light"})).unwrap();
    let back: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&prefs).unwrap()).unwrap();
    assert_eq!(back, json!({"palette": "inferno", "theme": "light"}));
}

#[test]
fn a_failed_card_choice_survives_other_cards_and_an_unreadable_file() {
    let dir = temp_dir("pendingcard");
    let prefs = dir.join("prefs.json");
    let mut a = harness(Start { prefs: Some(prefs.clone()), ..Start::default() });
    std::fs::create_dir(&prefs).unwrap();
    assert!(a.state_mut().command("ui.card", &json!({"card": "image", "on": false})).is_err());
    std::fs::remove_dir(&prefs).unwrap();
    // Another window hides another card; then the file can't be read for a while.
    std::fs::write(&prefs, r#"{"hiddenCards": ["Camera"]}"#).unwrap();
    let kept = std::fs::read(&prefs).unwrap();
    std::fs::write(&prefs, vec![b' '; 128 * 1024]).unwrap();
    assert!(a.state_mut().command("ui.theme", &json!({"mode": "light"})).is_err());
    std::fs::write(&prefs, kept).unwrap();
    // This window's next setting saves its Image choice beside the other window's.
    a.state_mut().command("ui.theme", &json!({"mode": "dark"})).unwrap();
    let back: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&prefs).unwrap()).unwrap();
    assert_eq!(back, json!({"hiddenCards": ["Camera", "Image"], "theme": "dark"}));
}

/// Every button on every ribbon tab, with whether it is enabled and why not.
fn ribbon_buttons(h: &mut Harness<'_, App>) -> Vec<(String, String, bool, Option<String>)> {
    let mut out = Vec::new();
    every_tab(h, |h, tab| {
        for n in h.query_all_by_role(Role::Button) {
            let a = n.accesskit_node();
            let label = a.label().map(|l| l.to_string()).unwrap_or_default();
            out.push((tab.to_owned(), label, a.is_disabled(), a.description().map(|d| d.to_string())));
        }
    });
    out
}

#[test]
fn the_browser_offers_what_the_desktop_does() {
    let dir = temp_dir("parity");
    let file = radiometric(&dir);
    let mut desktop = harness(Start { file: Some(file.clone()), browser: false, ..Start::default() });
    settle(&mut desktop);
    let mut browser = harness(Start { browser: true, ..Start::default() });
    browser.state_mut().open_files(vec![("r.jpg".to_owned(), std::fs::read(&file).unwrap())]);
    settle(&mut browser);
    // The same buttons, enabled alike and for the same reasons, on every tab.
    assert_eq!(ribbon_buttons(&mut browser), ribbon_buttons(&mut desktop));
    // Also with a line selected and its profile shown (its window's buttons too).
    for h in [&mut desktop, &mut browser] {
        h.state_mut().command("measure.add", &json!({ "items": [{ "shape": "2,2;40,30" }] })).unwrap();
        h.run_steps(2);
        h.get_by_label("Li1").click();
        h.run_steps(2);
        h.key_press(Key::Escape);
        assert!(plot_shown(h, "Li1"));
    }
    assert_eq!(ribbon_buttons(&mut browser), ribbon_buttons(&mut desktop));
    // The one exception: Quit, which a browser leaves to its tab.
    for (h, browser) in [(&mut desktop, false), (&mut browser, true)] {
        h.get_by_role_and_label(Role::Tab, "File").click();
        h.run_steps(2);
        let quit = h.get_by_role_and_label(Role::Button, "Quit").accesskit_node().is_disabled();
        assert_eq!(quit, browser);
        h.key_press(Key::Escape);
        h.run_steps(2);
    }
    let reason = browser.state_mut().command("ui.quit", &json!(null)).unwrap_err();
    assert!(reason.contains("close the tab"), "{reason}");
}

#[test]
fn in_a_browser_files_come_as_bytes_and_leave_as_downloads() {
    let dir = temp_dir("downloads");
    let file = radiometric(&dir);
    let mut h = harness(Start { browser: true, ..Start::default() });
    h.run_steps(2);
    // Open asks the page for its picker; nothing opens by itself.
    h.query_all_by_role_and_label(Role::Button, "Open…").next().unwrap().click();
    h.run_steps(2);
    assert!(h.state_mut().take_open_request());
    assert!(!h.state_mut().take_open_request(), "asked once");
    h.state_mut().open_files(vec![("r.jpg".to_owned(), std::fs::read(&file).unwrap())]);
    settle(&mut h);
    // Export › Picture… › PNG: a download named like the desktop's suggestion, with the bytes the desktop writes.
    h.get_by_role_and_label(Role::Tab, "Export").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Picture…").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::RadioButton, "PNG image").click();
    h.get_by_role_and_label(Role::Button, "Download").click();
    h.run_steps(2);
    let downloads = h.state_mut().take_downloads();
    assert_eq!(downloads.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["r-render.png"]);
    let mut desktop = harness(Start { file: Some(file.clone()), ..Start::default() });
    settle(&mut desktop);
    desktop.state_mut().command("export.render", &json!({ "path": dir.join("d.png") })).unwrap();
    assert_eq!(downloads[0].bytes, std::fs::read(dir.join("d.png")).unwrap());
    assert!(h.query_by_label("PNG image").is_none(), "the chooser closed");
    // Temperatures as TIFF.
    h.get_by_role_and_label(Role::Button, "Temperatures…").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::RadioButton, "TIFF, °C (32-bit float)").click();
    h.run_steps(1);
    h.get_by_role_and_label(Role::Button, "Download").click();
    h.run_steps(2);
    let downloads = h.state_mut().take_downloads();
    assert_eq!(downloads.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["r.tiff"], "as the desktop's dialog suggests");
    // As CSV for a spreadsheet: the bytes the desktop's command writes.
    h.get_by_role_and_label(Role::Button, "Temperatures…").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::RadioButton, "CSV, °C (text, for spreadsheets)").click();
    h.run_steps(1);
    h.get_by_role_and_label(Role::Button, "Download").click();
    h.run_steps(2);
    let downloads = h.state_mut().take_downloads();
    assert_eq!(downloads.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["r.csv"]);
    desktop.state_mut().command("export.temperatures", &json!({ "path": dir.join("d.csv") })).unwrap();
    assert_eq!(downloads[0].bytes, std::fs::read(dir.join("d.csv")).unwrap());
    // With semicolons for Excel in German or French, chosen under it; CSV and the separator are kept for the next
    // export, so the second time it is only Download.
    for first in [true, false] {
        h.get_by_role_and_label(Role::Button, "Temperatures…").click();
        h.run_steps(2);
        if first {
            h.get_by_label("Separator").click();
            h.run_steps(2);
            h.get_by_label("Semicolon, decimal comma (Excel in German, French)").click();
            h.run_steps(2);
        }
        h.get_by_role_and_label(Role::Button, "Download").click();
        h.run_steps(2);
        let downloads = h.state_mut().take_downloads();
        desktop.state_mut().command("export.temperatures", &json!({ "path": dir.join("s.csv"), "separator": "semicolon" })).unwrap();
        assert_eq!(downloads[0].bytes, std::fs::read(dir.join("s.csv")).unwrap());
        assert!(!downloads[0].bytes.contains(&b'.'));
    }
    // The measurements' statistics: refused without any, then as CSV (with the separator kept from before) or JSON.
    assert!(h.get_by_role_and_label(Role::Button, "Measure-\nments…").accesskit_node().is_disabled(), "no measurements yet");
    for s in [&mut h, &mut desktop] {
        s.state_mut().command("measure.add", &json!({ "items": [{ "shape": [10, 10, 20, 15], "name": "Panel" }] })).unwrap();
        s.run_steps(2);
    }
    for (label, name, params) in [
        ("CSV, °C (text, for spreadsheets)", "r-measurements.csv", json!({ "separator": "semicolon" })),
        ("JSON, °C", "r-measurements.json", json!({})),
    ] {
        h.get_by_role_and_label(Role::Button, "Measure-\nments…").click();
        h.run_steps(2);
        h.get_by_role_and_label(Role::RadioButton, label).click();
        h.run_steps(1);
        h.get_by_role_and_label(Role::Button, "Download").click();
        h.run_steps(2);
        let downloads = h.state_mut().take_downloads();
        assert_eq!(downloads.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), [name]);
        let mut params = params;
        params["path"] = json!(dir.join(name));
        desktop.state_mut().command("export.measurements", &params).unwrap();
        assert_eq!(downloads[0].bytes, std::fs::read(dir.join(name)).unwrap(), "{name}");
    }
    // The uncertainty map: a chooser of one entry, then the bytes the desktop's command writes.
    for s in [&mut h, &mut desktop] {
        s.state_mut().command("params.uncertainty", &json!({ "emissivity": 0.02 })).unwrap();
    }
    // Uncertainties given: the Uncertainty group shows, though the tools are off.
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Uncertainty\nmap…").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Download").click();
    h.run_steps(2);
    let downloads = h.state_mut().take_downloads();
    assert_eq!(downloads.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["r-uncertainty.tiff"]);
    desktop.state_mut().command("export.uncertainty", &json!({ "path": dir.join("u.tiff") })).unwrap();
    assert_eq!(downloads[0].bytes, std::fs::read(dir.join("u.tiff")).unwrap());
    // The desktop chooses the format first too, then asks where (its dialog isn't opened here).
    desktop.get_by_role_and_label(Role::Tab, "Export").click();
    desktop.run_steps(2);
    desktop.get_by_role_and_label(Role::Button, "Temperatures…").click();
    desktop.run_steps(2);
    assert!(desktop.query_by_role_and_label(Role::Button, "Save…").is_some());
    desktop.key_press(egui::Key::Escape);
    desktop.run_steps(2);
    assert!(desktop.query_by_role_and_label(Role::Button, "Save…").is_none(), "Escape closes it");
    desktop.get_by_role_and_label(Role::Button, "Temperatures…").click();
    desktop.run_steps(2);
    // Escape on the open separator list closes the list, not the chooser.
    desktop.get_by_role_and_label(Role::RadioButton, "CSV, °C (text, for spreadsheets)").click();
    desktop.run_steps(1);
    desktop.get_by_label("Separator").click();
    desktop.run_steps(2);
    desktop.key_press(egui::Key::Escape);
    desktop.run_steps(2);
    assert!(desktop.query_by_role_and_label(Role::Button, "Save…").is_some(), "the chooser stays");
    desktop.get_by_role_and_label(Role::Button, "Cancel").click();
    desktop.run_steps(2);
    assert!(desktop.query_by_role_and_label(Role::Button, "Save…").is_none(), "and so does Cancel");
}

#[test]
fn settings_can_live_outside_a_file() {
    use std::cell::RefCell;
    use std::rc::Rc;
    /// A browser's storage: text kept under one key.
    struct Memory(Rc<RefCell<String>>);
    impl planck_ui_egui::SettingsStore for Memory {
        fn load(&self) -> planck_engine::Prefs {
            planck_engine::Prefs::from_text(self.0.borrow().as_bytes())
        }
        fn save(&self, prefs: &planck_engine::Prefs) -> Result<(), String> {
            *self.0.borrow_mut() = prefs.to_text()?;
            Ok(())
        }
    }
    let kept = Rc::new(RefCell::new(String::new()));
    let mut h = harness(Start { store: Some(Box::new(Memory(Rc::clone(&kept)))), browser: true, ..Start::default() });
    h.state_mut().command("ui.theme", &json!({"mode": "light"})).unwrap();
    h.state_mut().command("view.unit", &json!({"unit": "k"})).unwrap();
    let back: serde_json::Value = serde_json::from_str(&kept.borrow()).unwrap();
    assert_eq!(back, json!({"theme": "light", "unit": "k"}));
    let h = harness(Start { store: Some(Box::new(Memory(Rc::clone(&kept)))), browser: true, ..Start::default() });
    assert_eq!(h.state().theme(), ThemePreference::Light);
    assert_eq!(h.state().session().view().unit, planck_thermogram::Unit::Kelvin);
}

/// Two presses and releases at `at` in one frame: a double-click (the harness moves a quarter second a frame,
/// beyond a double-click's 0.3 s).
fn double_click_at(h: &mut Harness<'_, App>, at: egui::Pos2) {
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(1);
    for _ in 0..2 {
        for pressed in [true, false] {
            h.input_mut().events.push(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
    }
    h.run_steps(2);
}

/// Whether the profile window shows `name`'s plot, after the frames a new window takes to appear.
fn plot_shown(h: &mut Harness<'_, App>, name: &str) -> bool {
    h.run_steps(3);
    h.query_by_label(&format!("Temperature along {name}")).is_some()
}

#[test]
fn a_line_is_drawn_by_two_clicks_and_clicking_it_shows_its_profile() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    h.get_by_role_and_label(Role::Tab, "Measure").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Line tool").click();
    h.run_steps(2);
    let (a, b) = (egui::pos2(300.0, 350.0), egui::pos2(550.0, 450.0));
    click_at(&mut h, a);
    h.run_steps(2);
    assert!(h.state().session().doc().unwrap().measurements.is_empty(), "one point is no line yet");
    click_at(&mut h, b);
    h.run_steps(2);
    let doc = h.state().session().doc().unwrap();
    assert_eq!(doc.measurements.len(), 1);
    assert!(matches!(doc.measurements[0].shape, planck_thermogram::Shape::Line { .. }));
    // Added, selected and its profile shown; Esc closes it.
    assert_eq!(h.state().selected(), Some(0));
    assert!(plot_shown(&mut h, "Li1"));
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(!plot_shown(&mut h, "Li1"));
    // The Line tool stays; Esc again goes back to Select.
    assert_eq!(h.state().tool(), "line");
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().tool(), "select");
    // A click elsewhere draws nothing more; a click on the line shows its profile again.
    click_at(&mut h, egui::pos2(300.0, 450.0));
    h.run_steps(2);
    assert_eq!((h.state().session().doc().unwrap().measurements.len(), h.state().selected()), (1, None));
    click_at(&mut h, a + (b - a) / 2.0);
    h.run_steps(2);
    assert_eq!(h.state().selected(), Some(0));
    assert!(plot_shown(&mut h, "Li1"));
    // Removed: the profile goes with it.
    h.get_by_role_and_label(Role::Button, "Remove").click();
    h.run_steps(2);
    assert!(!plot_shown(&mut h, "Li1"));
}

#[test]
fn a_polyline_ends_with_enter_or_a_double_click_and_esc_cancels_it() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    let count = |h: &Harness<'_, App>| h.state().session().doc().unwrap().measurements.len();
    let points = [egui::pos2(300.0, 350.0), egui::pos2(400.0, 450.0), egui::pos2(500.0, 330.0), egui::pos2(600.0, 420.0)];
    // Esc cancels.
    h.state_mut().command("ui.drawPolyline", &json!(null)).unwrap();
    click_at(&mut h, points[0]);
    h.run_steps(2);
    h.key_press(Key::Escape);
    h.run_steps(2);
    click_at(&mut h, points[1]);
    h.run_steps(2);
    assert_eq!(count(&h), 0);
    // (That click began another: let go of it. Choosing the tool again would keep it.)
    h.key_press(Key::Escape);
    h.run_steps(2);
    // Enter with two points: too few, and drawing goes on; Backspace takes one back.
    h.state_mut().command("ui.drawPolyline", &json!(null)).unwrap();
    for p in &points[..2] {
        click_at(&mut h, *p);
        h.run_steps(2);
    }
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(count(&h), 0);
    click_at(&mut h, points[3]);
    h.run_steps(2);
    h.key_press(Key::Backspace);
    h.run_steps(2);
    click_at(&mut h, points[2]);
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(2);
    let shape = h.state().session().doc().unwrap().measurements[0].shape.clone();
    let planck_thermogram::Shape::Polyline { points: drawn } = shape else { panic!("a polyline: {shape:?}") };
    assert_eq!(drawn.len(), 3);
    assert!(plot_shown(&mut h, "Pl1"));
    // A double-click on the last point ends it too (the plot window, over the picture, closed first).
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(!plot_shown(&mut h, "Pl1"));
    h.state_mut().command("ui.drawPolyline", &json!(null)).unwrap();
    for p in &points[..3] {
        click_at(&mut h, *p + egui::vec2(0.0, 40.0));
        h.run_steps(2);
    }
    double_click_at(&mut h, points[3] + egui::vec2(0.0, 40.0));
    let shape = h.state().session().doc().unwrap().measurements[1].shape.clone();
    assert!(matches!(shape, planck_thermogram::Shape::Polyline { ref points } if points.len() == 4), "{shape:?}");
    assert!(plot_shown(&mut h, "Pl2"));
}

#[test]
fn in_a_browser_a_profile_downloads_the_bytes_the_command_saves() {
    let dir = temp_dir("profile-download");
    let file = radiometric(&dir);
    let mut h = harness(Start { browser: true, ..Start::default() });
    h.state_mut().open_files(vec![("r.jpg".to_owned(), std::fs::read(&file).unwrap())]);
    settle(&mut h);
    h.state_mut().command("measure.add", &json!({ "items": [{ "shape": "2,2;40,30;60,5" }] })).unwrap();
    h.run_steps(2);
    h.get_by_label("Pl1").click();
    h.run_steps(2);
    h.key_press(Key::Escape); // ends the rename a click on the name starts
    h.run_steps(2);
    assert!(plot_shown(&mut h, "Pl1"));
    h.get_by_role_and_label(Role::Button, "Save CSV…").click();
    h.run_steps(2);
    let downloads = h.state_mut().take_downloads();
    assert_eq!(downloads.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["r-Pl1.csv"]);
    let mut desktop = harness(Start { file: Some(file.clone()), ..Start::default() });
    settle(&mut desktop);
    desktop.state_mut().command("measure.add", &json!({ "items": [{ "shape": "2,2;40,30;60,5" }] })).unwrap();
    desktop.state_mut().command("measure.saveProfile", &json!({ "name": "Pl1", "path": dir.join("p.csv") })).unwrap();
    assert_eq!(downloads[0].bytes, std::fs::read(dir.join("p.csv")).unwrap());
}

/// A drag with the primary button from `from` to `to`, in steps.
fn drag(h: &mut Harness<'_, App>, from: egui::Pos2, to: egui::Pos2) {
    h.hover_at(from);
    h.run_steps(1);
    h.drag_at(from);
    h.run_steps(1);
    for i in 1..=6 {
        h.hover_at(from + (to - from) * (i as f32 / 6.0));
        h.run_steps(1);
    }
    h.drop_at(to);
    h.run_steps(2);
}

fn path_of(h: &Harness<'_, App>, i: usize) -> Vec<(f32, f32)> {
    h.state().session().doc().unwrap().measurements[i].shape.path().unwrap()
}

#[test]
fn a_line_drags_whole_or_by_a_point_and_stays_on_the_image() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("ui.drawLine", &json!(null)).unwrap();
    let (a, b) = (egui::pos2(300.0, 350.0), egui::pos2(550.0, 450.0));
    click_at(&mut h, a);
    h.run_steps(2);
    click_at(&mut h, b);
    h.run_steps(2);
    h.key_press(Key::Escape); // the profile window, over the picture's bottom left
    h.run_steps(2);
    h.key_press(Key::Escape); // the Select tool, to drag it
    h.run_steps(2);
    let before = path_of(&h, 0);
    // By its middle: both ends move alike.
    let mid = a + (b - a) / 2.0;
    drag(&mut h, mid, mid + egui::vec2(60.0, -40.0));
    let moved = path_of(&h, 0);
    let shift = |k: usize| (moved[k].0 - before[k].0, moved[k].1 - before[k].1);
    assert!(shift(0).0 > 0.0 && shift(0).1 < 0.0, "{before:?} → {moved:?}");
    assert!((shift(0).0 - shift(1).0).abs() < 1e-3 && (shift(0).1 - shift(1).1).abs() < 1e-3, "the same shape");
    // By its end, far past the image's right edge: only that end moves, and it stops on the image.
    let end = a + egui::vec2(60.0, -40.0) + (b - a);
    drag(&mut h, end, end + egui::vec2(2000.0, 0.0));
    let dragged = path_of(&h, 0);
    assert_eq!(dragged[0], moved[0]);
    assert!(dragged[1].0 > moved[1].0 && dragged[1].0 < 80.0, "{dragged:?}");
    // What a drag leaves, the command takes as it is.
    let shape = json!([[dragged[0].0, dragged[0].1], [dragged[1].0, dragged[1].1]]);
    h.state_mut().command("measure.setShape", &json!({ "index": 0, "shape": shape })).unwrap();
}

#[test]
fn another_file_closes_the_profile_and_ends_a_drawing() {
    let dir = temp_dir("profile-file");
    let file = radiometric(&dir);
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("measure.add", &json!({ "items": [{ "shape": "2,2;40,30" }] })).unwrap();
    h.run_steps(2);
    h.get_by_label("Li1").click();
    h.run_steps(2);
    h.key_press(Key::Escape);
    assert!(plot_shown(&mut h, "Li1"));
    h.state_mut().command("ui.drawPolyline", &json!(null)).unwrap();
    click_at(&mut h, egui::pos2(500.0, 300.0));
    h.run_steps(2);
    h.state_mut().open_path(&file);
    // The line added is an unsaved change: let go.
    // A frame to ask, one for the question to show.
    h.run_steps(3);
    h.get_by_role_and_label(Role::Button, "Don't save").click();
    settle(&mut h);
    assert!(!plot_shown(&mut h, "Li1"));
    // Clicks no longer draw: two more and Enter add nothing.
    for p in [egui::pos2(520.0, 320.0), egui::pos2(560.0, 300.0)] {
        click_at(&mut h, p);
        h.run_steps(2);
    }
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert!(h.state().session().doc().unwrap().measurements.iter().all(|m| m.shape.path().is_none()));
}

#[test]
fn a_drawing_tool_stays_chosen_for_the_next_shape_until_another_or_esc() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    let count = |h: &Harness<'_, App>| h.state().session().doc().unwrap().measurements.len();
    h.get_by_role_and_label(Role::Button, "Line tool").click();
    h.run_steps(2);
    click_at(&mut h, egui::pos2(300.0, 350.0));
    h.run_steps(2);
    // Polyline while a line is begun: switches, starting afresh.
    // In the lines' flyout (a right click on their slot).
    h.get_by_role_and_label(Role::Button, "Line tool").click_secondary();
    h.run_steps(2);
    h.get_by_label("Polyline").click();
    h.run_steps(2);
    assert_eq!(h.state().tool(), "polyline");
    // The slot shows it now.
    assert_eq!(h.get_by_role_and_label(Role::Button, "Polyline tool").accesskit_node().toggled(), Some(egui::accesskit::Toggled::True));
    for round in 0..2 {
        let dy = 60.0 * round as f32;
        for p in [egui::pos2(400.0, 350.0 + dy), egui::pos2(500.0, 420.0 + dy), egui::pos2(600.0, 330.0 + dy)] {
            click_at(&mut h, p);
            h.run_steps(2);
        }
        h.key_press(Key::Enter);
        h.run_steps(2);
        // The tool stays: the next clicks draw another.
        assert_eq!(count(&h), round + 1);
        assert_eq!(path_of(&h, round).len(), 3);
        // Esc closes its profile, over the picture, first; the tool stays.
        assert!(plot_shown(&mut h, &format!("Pl{}", round + 1)));
        h.key_press(Key::Escape);
        h.run_steps(2);
        assert_eq!(h.state().tool(), "polyline");
    }
    assert_eq!(h.state().tool(), "polyline");
    // Esc: the Select tool, and clicks draw nothing.
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().tool(), "select");
    for p in [egui::pos2(420.0, 560.0), egui::pos2(520.0, 580.0)] {
        click_at(&mut h, p);
        h.run_steps(2);
    }
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(count(&h), 2);
    // The tools' letters choose them; not while a field has the keyboard.
    h.key_press(Key::B);
    h.run_steps(2);
    assert_eq!(h.state().tool(), "box");
    h.key_press(Key::A);
    h.run_steps(2);
    assert_eq!(h.state().tool(), "select");
}

#[test]
fn a_lines_statistics_in_the_inspector_open_its_profile_without_renaming_it() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("measure.add", &json!({ "items": [{ "shape": "2,2;40,30" }] })).unwrap();
    // The Image card hidden, so the Measurements card lies above the folder strip.
    h.state_mut().command("ui.card", &json!({"card": "image", "on": false})).unwrap();
    h.run_steps(2);
    let stats = h.state().session().doc().unwrap().measurements.iter().position(|m| m.display_label() == "Li1").unwrap();
    h.get(egui_kittest::kittest::by().label_contains("max ").label_contains("mean ").include_labels()).click();
    h.run_steps(2);
    assert_eq!(h.state().selected(), Some(stats));
    assert!(plot_shown(&mut h, "Li1"));
    assert!(h.query_by_role(Role::TextInput).is_none(), "no rename started");
}

#[test]
fn the_folder_strip_shows_the_folder_and_opens_a_file_by_a_click() {
    let dir = temp_dir("strip");
    for (name, c) in [("a.png", 10.0), ("b.png", 20.0), ("c.png", 30.0)] {
        png16(&dir.join(name), c);
    }
    let mut h = harness(Start { file: Some(dir.join("b.png")), ..Start::default() });
    settle(&mut h);
    // Each file is a button named by its file name; the open one is marked as selected.
    let thumb = |h: &Harness<'_, App>, name: &str| {
        h.query_by_role_and_label(Role::Button, name).map(|n| n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True))
    };
    // The window keeps asking for frames until every thumbnail is made, with nothing else happening (no input).
    let made = |h: &Harness<'_, App>| ["a.png", "b.png", "c.png"].iter().all(|n| h.state().strip_texture(n));
    for _ in 0..2000 {
        if made(&h) {
            break;
        }
        assert!(h.ctx.has_requested_repaint(), "the strip stopped asking for frames before its thumbnails were made");
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(made(&h), "thumbnails not made");
    assert_eq!((thumb(&h, "a.png"), thumb(&h, "b.png"), thumb(&h, "c.png")), (Some(false), Some(true), Some(false)));
    h.get_by_role_and_label(Role::Button, "c.png").click();
    h.run_steps(2);
    settle(&mut h);
    assert_eq!(h.state().session().doc().unwrap().path, dir.join("c.png"));
    assert_eq!(h.state().session().folder().len(), 3, "the folder stays as listed");
    assert_eq!(thumb(&h, "c.png"), Some(true));
    // Hidden from the View tab's switch; a folder of one file has no strip either.
    // A new palette makes them anew, again without input.
    h.state_mut().command("view.palette", &json!({ "palette": "rainbow" })).unwrap();
    h.step();
    assert!(!made(&h));
    for _ in 0..2000 {
        if made(&h) {
            break;
        }
        assert!(h.ctx.has_requested_repaint(), "the strip stopped asking for frames after a new palette");
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(made(&h));
    h.state_mut().command("ui.strip", &json!({ "on": false })).unwrap();
    h.run_steps(2);
    assert_eq!(thumb(&h, "a.png"), None);
    h.state_mut().command("ui.strip", &json!({ "on": true })).unwrap();
    let alone = temp_dir("strip-alone");
    png16(&alone.join("only.png"), 15.0);
    h.state_mut().command("file.open", &json!({ "path": alone.join("only.png") })).unwrap();
    h.run_steps(3);
    assert_eq!(h.query_by_role_and_label(Role::Button, "only.png").map(|_| ()), None);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&alone);
}

/// A press and release of the right button at `at`: opens the right-click menu there.
fn right_click_at(h: &mut Harness<'_, App>, at: egui::Pos2) {
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE });
    }
    h.run_steps(2);
}

/// Clicks a menu item and returns the text that frame put on the clipboard, if any.
fn choose(h: &mut Harness<'_, App>, item: &str) -> Option<String> {
    h.get_by_label(item).click();
    h.step();
    let copied = h.output().platform_output.commands.iter().find_map(|c| match c {
        egui::OutputCommand::CopyText(t) => Some(t.clone()),
        _ => None,
    });
    h.run_steps(2);
    copied
}

#[test]
fn the_right_click_menu_copies_values_and_pastes_them_back() {
    let dir = temp_dir("menu");
    let mut h = harness(Start { file: Some(radiometric(&dir)), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("measure.add", &json!({ "items": [{ "shape": [32, 24], "name": "Mid" }] })).unwrap();
    h.state_mut().command("ui.strip", &json!({ "on": false })).unwrap();
    h.run_steps(2);
    // The spot sits in the middle of the fitted picture, the canvas's centre.
    let pane = h.get_by_label("Image").rect();
    let ribbon_bottom = h.get_by_role_and_label(Role::Button, "Fit").rect().bottom() + 20.0;
    let status_top = 800.0 - 26.0;
    let mid = egui::pos2((TOOL_PANE + pane.left() - 12.0) / 2.0, (ribbon_bottom + status_top) / 2.0);
    let spot = h.state().session().doc().unwrap().measurements.len() - 1;
    let found = [-6.0, -3.0, 0.0, 3.0, 6.0].into_iter().find(|dy| {
        right_click_at(&mut h, mid + egui::vec2(0.0, *dy));
        let on_spot = h.state().selected() == Some(spot);
        if !on_spot {
            h.key_press(Key::Escape);
            h.run_steps(2);
        }
        on_spot
    });
    assert!(found.is_some(), "no right-click near {mid:?} opened the spot's menu");
    // On a measurement: its readings, as text for a spreadsheet.
    let readings = choose(&mut h, "Copy readings of Mid").expect("copied");
    assert!(readings.starts_with("Name\tKind\tMin (°C)") && readings.contains("\nMid\tspot\t"), "{readings}");
    assert_eq!(h.state().session().status, "Copied readings of Mid");

    // On its row in the inspector: the measurement, copied and pasted (in its very place, so left out).
    let row = h.get_by_label("Mid").rect().center();
    right_click_at(&mut h, row);
    assert!(h.query_by_label("Copy range").is_none(), "the card's own menu");
    assert!(choose(&mut h, "Copy Mid").is_some_and(|t| t.contains("measure.add")));
    right_click_at(&mut h, row);
    assert!(choose(&mut h, "Paste measurements").is_none(), "a paste copies nothing");
    assert_eq!(h.state().session().status, "Nothing pasted: the measurement is already here");

    // The parameters, copied, changed and pasted back.
    let before = h.state().session().doc().unwrap().t.metadata.radiometry.unwrap();
    let empty = mid + egui::vec2(40.0, 40.0);
    right_click_at(&mut h, empty);
    assert!(h.query_by_label("Copy readings of Mid").is_none(), "not on the spot");
    assert!(choose(&mut h, "Copy parameters").is_some_and(|t| t.contains("params.set")));
    h.state_mut().command("params.set", &json!({ "emissivity": 0.5 })).unwrap();
    right_click_at(&mut h, empty);
    assert!(choose(&mut h, "Paste parameters").is_none(), "a paste copies nothing");
    assert_eq!(h.state().session().doc().unwrap().t.metadata.radiometry.unwrap(), before);
    assert_eq!(h.state().session().status, "Pasted parameters");

    // On the inspector's Parameters card too (the Image and Histogram cards above it hidden, so it is in the window).
    for card in ["image", "histogram"] {
        h.state_mut().command("ui.card", &json!({ "card": card, "on": false })).unwrap();
    }
    h.run_steps(2);
    let field = h.get_by_label("Emissivity").rect().center();
    right_click_at(&mut h, field);
    assert!(h.query_by_label("Copy parameters").is_some() && h.query_by_label("Copy range").is_none(), "the card's own menu");
    h.key_press(Key::Escape);
    h.run_steps(2);

    // Ctrl+V pastes from the clipboard (copied in another window, say); other text is refused.
    let n = h.state().session().doc().unwrap().measurements.len();
    let text = r#"{"cmd":"measure.add","params":{"items":[{"shape":[5,5],"name":"Corner"}]}}"#;
    h.event(egui::Event::Paste(text.to_owned()));
    h.run_steps(2);
    assert_eq!(h.state().session().doc().unwrap().measurements.len(), n + 1);
    h.event(egui::Event::Paste("hello".to_owned()));
    h.run_steps(2);
    assert!(h.state().session().status.starts_with("error: "), "{}", h.state().session().status);
    assert_eq!(h.state().session().doc().unwrap().measurements.len(), n + 1);
    // Ctrl+V is not V (the visible photo).
    let ctrl = egui::Modifiers::COMMAND;
    h.event_modifiers(egui::Event::Key { key: Key::V, physical_key: None, pressed: true, repeat: false, modifiers: ctrl }, ctrl);
    h.run_steps(2);
    assert_eq!(h.state().session().view().mode, Mode::Thermal);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn controls_outside_the_window_are_greyed_as_the_ribbon_is() {
    let mode = |m: &str| json!({ "mode": m });
    let mut h = harness(Start::default());
    h.run_steps(2);
    for m in ["thermal", "overlay", "visible"] {
        assert!(h.state().disabled_reason("view.mode", &mode(m)).is_some(), "{m} without a file");
    }
    assert!(h.state().disabled_reason("file.next", &serde_json::Value::Null).is_some());
    // A file that holds temperatures only: thermal, not the photo views.
    let dir = temp_dir("greyed");
    let plain = dir.join("a.png");
    png16(&plain, 20.0);
    h.state_mut().open_path(&plain);
    settle(&mut h);
    assert!(h.state().disabled_reason("view.mode", &mode("thermal")).is_none());
    assert!(h.state().disabled_reason("view.mode", &mode("overlay")).is_some());
    assert!(h.state().disabled_reason("view.mode", &mode("visible")).is_some());
    // One with a photo and its alignment: all three.
    h.state_mut().open_path(&radiometric(&dir));
    settle(&mut h);
    for m in ["thermal", "overlay", "visible"] {
        assert!(h.state().disabled_reason("view.mode", &mode(m)).is_none(), "{m}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_view_chosen_by_command_fits_the_picture_as_the_ribbon_does() {
    let dir = temp_dir("mode-fit");
    let mut h = harness(Start { file: Some(radiometric(&dir)), ..Start::default() });
    settle(&mut h);
    let zoom = |h: &Harness<'_, App>| -> String {
        h.query_all_by_label_contains(" %").filter_map(|n| n.value().or_else(|| n.accesskit_node().label().map(|l| l.to_string()))).collect()
    };
    h.state_mut().command("view.mode", &json!({ "mode": "visible" })).unwrap();
    h.run_steps(2);
    let fitted = zoom(&h);
    h.state_mut().command("view.mode", &json!({ "mode": "thermal" })).unwrap();
    h.state_mut().command("ui.zoomIn", &json!(null)).unwrap();
    h.run_steps(2);
    h.state_mut().command("view.mode", &json!({ "mode": "visible" })).unwrap();
    h.run_steps(2);
    assert_eq!(zoom(&h), fitted, "fitted again");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_view_chosen_after_a_zoom_not_yet_drawn_is_fitted() {
    let dir = temp_dir("mode-zoom");
    let mut h = harness(Start { file: Some(radiometric(&dir)), ..Start::default() });
    settle(&mut h);
    let zoom = |h: &Harness<'_, App>| -> String {
        h.query_all_by_label_contains(" %").filter_map(|n| n.value().or_else(|| n.accesskit_node().label().map(|l| l.to_string()))).collect()
    };
    h.state_mut().command("view.mode", &json!({ "mode": "visible" })).unwrap();
    h.run_steps(2);
    let fitted = zoom(&h);
    h.state_mut().command("view.mode", &json!({ "mode": "thermal" })).unwrap();
    h.run_steps(2);
    // Both before the next frame: the zoom is dropped for the fit.
    h.state_mut().command("ui.zoom100", &json!(null)).unwrap();
    h.state_mut().command("view.mode", &json!({ "mode": "visible" })).unwrap();
    h.run_steps(2);
    assert_eq!(zoom(&h), fitted);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn background_work_is_taken_in_without_a_frame() {
    let dir = temp_dir("poll");
    let (a, b) = (dir.join("a.png"), dir.join("b.png"));
    png16(&a, 20.0);
    png16(&b, 30.0);
    let mut h = harness(Start { file: Some(a.clone()), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("file.next", &json!(null)).unwrap();
    let open = |h: &Harness<'_, App>| h.state().session().doc().map(|d| d.path.clone());
    // No frame: only the polling, as while the window is minimised.
    let start = std::time::Instant::now();
    while h.state_mut().poll_background() && start.elapsed() < std::time::Duration::from_secs(10) {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(open(&h), Some(b));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_new_file_is_fitted_even_after_a_zoom_not_yet_drawn() {
    let dir = temp_dir("file-zoom");
    let (a, b) = (dir.join("a.png"), dir.join("b.png"));
    png16(&a, 20.0);
    png16(&b, 30.0);
    let mut h = harness(Start { file: Some(a), ..Start::default() });
    settle(&mut h);
    let zoom = |h: &Harness<'_, App>| -> String {
        h.query_all_by_label_contains(" %").filter_map(|n| n.value().or_else(|| n.accesskit_node().label().map(|l| l.to_string()))).collect()
    };
    let fitted = zoom(&h);
    h.state_mut().command("ui.zoom100", &json!(null)).unwrap();
    h.state_mut().open_path(&b);
    settle(&mut h);
    assert_eq!(zoom(&h), fitted);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The colour scale's high and low (°C) and whether it fits the image.
fn scale(h: &Harness<'_, App>) -> (f32, f32, bool) {
    let v = h.state().session().view();
    (v.range.0, v.range.1, v.auto_range)
}

#[test]
fn the_inspector_sets_the_range_with_fields_and_fit() {
    let dir = temp_dir("scale-fields");
    let mut h = harness(Start { file: Some(radiometric(&dir)), ..Start::default() });
    settle(&mut h);
    let (lo, hi, auto) = scale(&h);
    assert!(auto);
    // Typed: the high bound, and fitting stops.
    h.get_by_label("Colour scale high").click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label("Colour scale high").type_text("45");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(scale(&h), (lo, 45.0, false));
    h.get_by_label("Colour scale low").click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label("Colour scale low").type_text("15");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(scale(&h), (15.0, 45.0, false));
    // As on the ribbon: a high below the low reverses the palette, the low stays.
    h.get_by_label("Colour scale high").click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label("Colour scale high").type_text("5");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(scale(&h), (15.0, 5.0, false));
    // Fit to image fits again; off again keeps the range.
    h.get_by_label("Colour scale fit to image").click();
    h.run_steps(2);
    assert_eq!(scale(&h), (lo, hi, true));
    h.get_by_label("Colour scale fit to image").click();
    h.run_steps(2);
    assert_eq!(scale(&h), (lo, hi, false));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dragging_the_colour_bar_moves_a_bound_or_both_and_a_double_click_fits() {
    let dir = temp_dir("scale-bar");
    let mut h = harness(Start { file: Some(radiometric(&dir)), ..Start::default() });
    settle(&mut h);
    // Until the pane's layout has settled (its cards open over a few frames).
    h.run_steps(10);
    let (lo, hi, _) = scale(&h);
    let bar = h.get_by_label("Colour bar").rect();
    let quarter = bar.width() / 4.0;
    let span = hi - lo;
    let close = |a: f32, b: f32| (a - b).abs() < span * 0.02;
    // The high end, a quarter of the bar to the left: a quarter of the range lower.
    drag(&mut h, egui::pos2(bar.right() - 2.0, bar.center().y), egui::pos2(bar.right() - 2.0 - quarter, bar.center().y));
    let (l, u, auto) = scale(&h);
    assert!(!auto);
    assert!(close(l, lo) && close(u, hi - span / 4.0), "{l} {u}");
    // The middle: both move by the same.
    let bar = h.get_by_label("Colour bar").rect();
    drag(&mut h, bar.center(), bar.center() + egui::vec2(bar.width() / 3.0, 0.0));
    let (l2, u2, _) = scale(&h);
    assert!(close(u2 - l2, u - l) && close(l2 - l, (u - l) / 3.0), "{l2} {u2}");
    // The low end can't pass the high one.
    let bar = h.get_by_label("Colour bar").rect();
    drag(&mut h, egui::pos2(bar.left() + 2.0, bar.center().y), egui::pos2(bar.right() + 50.0, bar.center().y));
    let (l3, u3, _) = scale(&h);
    assert!(l3 < u3 && close(u3, u2), "{l3} {u3}");
    // A double-click fits again.
    let at = h.get_by_label("Colour bar").rect().center();
    double_click_at(&mut h, at);
    h.run_steps(2);
    assert_eq!(scale(&h), (lo, hi, true));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_last_move_of_a_bar_drag_counts_when_it_comes_with_the_release() {
    let dir = temp_dir("scale-release");
    let mut h = harness(Start { file: Some(radiometric(&dir)), ..Start::default() });
    settle(&mut h);
    h.run_steps(10);
    let (lo, hi, _) = scale(&h);
    let bar = h.get_by_label("Colour bar").rect();
    let (from, mid, to) = (bar.center(), bar.center() + egui::vec2(10.0, 0.0), bar.center() + egui::vec2(bar.width() / 4.0, 0.0));
    h.hover_at(from);
    h.run_steps(1);
    h.drag_at(from);
    h.run_steps(1);
    h.hover_at(mid);
    h.run_steps(1);
    // The last move and the release in one frame (`event` would give each its own).
    h.input_mut().events.push(egui::Event::PointerMoved(to));
    h.input_mut().events.push(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(2);
    let (l, u, _) = scale(&h);
    let shift = (hi - lo) / 4.0;
    assert!((l - lo - shift).abs() < (hi - lo) * 0.02 && (u - hi - shift).abs() < (hi - lo) * 0.02, "{l} {u}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The x of a break on the inspector's colour bar.
fn break_x(h: &Harness<'_, App>, b: f32) -> f32 {
    let bar = h.get_by_label("Colour bar").rect();
    let (lo, hi) = h.state().session().view().range;
    // The bar's control is as wide as its colours (its handles reach only above and below).
    bar.left() + bar.width() * (b - lo) / (hi - lo)
}

#[test]
fn the_inspector_steps_the_colours_and_moves_and_removes_breaks() {
    let dir = temp_dir("steps");
    let prefs = dir.join("prefs.json");
    let start = || Start { file: Some(radiometric(&dir)), prefs: Some(prefs.clone()), ..Start::default() };
    let mut h = harness(start());
    settle(&mut h);
    h.run_steps(10);
    let colours = |h: &Harness<'_, App>| h.state().session().view().colours;
    assert_eq!(colours(&h), 0);
    assert!(h.query_by_label("Breaks on the colour bar").is_none(), "smooth: no breaks shown");
    // Switched on: 8 colours, even breaks; − and + change the number.
    h.get_by_label("Discrete colours").click();
    h.run_steps(3);
    assert_eq!(colours(&h), 8);
    assert_eq!(h.state().session().breaks().len(), 7);
    h.get_by_label("Fewer colours").click();
    h.run_steps(2);
    h.get_by_label("Fewer colours").click();
    h.run_steps(3);
    assert_eq!(colours(&h), 6);
    // A break's field: placed by hand, and Even breaks spreads them again.
    let even = h.state().session().breaks();
    h.get_by_label("Break 2").click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label("Break 2").type_text(&format!("{:.1}", even[1] + 1.0));
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(h.state().session().breaks_placed());
    assert!((h.state().session().breaks()[1] - (even[1] + 1.0)).abs() < 0.06);
    h.get_by_label("Even breaks").click();
    h.run_steps(3);
    assert_eq!(h.state().session().breaks(), even);
    // A marker dragged a quarter of the bar to the right: its break moves, the others stay.
    h.run_steps(5);
    let bar = h.get_by_label("Colour bar").rect();
    let y = h.get_by_label("Breaks on the colour bar").rect().center().y;
    let x = break_x(&h, even[0]);
    drag(&mut h, egui::pos2(x, y), egui::pos2(x + bar.width() / 20.0, y));
    let (lo, hi) = h.state().session().view().range;
    let moved = h.state().session().breaks();
    assert!((moved[0] - (even[0] + (hi - lo) / 20.0)).abs() < (hi - lo) * 0.01, "{moved:?} from {even:?}");
    assert_eq!(moved[1..], even[1..]);
    // Not past its neighbour.
    let x = break_x(&h, moved[0]);
    drag(&mut h, egui::pos2(x, y), egui::pos2(bar.right() + 40.0, y));
    let past = h.state().session().breaks();
    assert!(past[0] < past[1] && past[1] == even[1], "{past:?}");
    // A right-click removes it: one colour fewer.
    let x = break_x(&h, past[1]);
    right_click_at(&mut h, egui::pos2(x, y));
    assert_eq!(colours(&h), 5);
    assert_eq!(h.state().session().breaks().len(), 4);
    // The number of colours is kept for the next start; the breaks placed are not.
    let mut h = harness(start());
    settle(&mut h);
    assert_eq!(colours(&h), 5);
    assert!(!h.state().session().breaks_placed());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_ribbon_chooses_smooth_or_a_number_of_colours() {
    let dir = temp_dir("ribbon-colours");
    let mut h = harness(Start { file: Some(radiometric(&dir)), ..Start::default() });
    settle(&mut h);
    h.get_by_label("Colours").click();
    h.run_steps(2);
    h.get_by_label("12 colours").click();
    h.run_steps(2);
    assert_eq!(h.state().session().view().colours, 12);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_colour_count_not_saved_is_saved_when_asked_again() {
    let dir = temp_dir("colours-save");
    let prefs = dir.join("prefs.json");
    let mut h = harness(Start { prefs: Some(prefs.clone()), ..Start::default() });
    // The file can't be written (a folder in its place): the command says so, the count holds for this run.
    std::fs::create_dir(&prefs).unwrap();
    assert!(h.state_mut().command("scale.steps", &json!({"n": 6})).is_err());
    assert_eq!(h.state().session().view().colours, 6);
    // Asked again once it can be written: saved, though the count didn't change.
    std::fs::remove_dir(&prefs).unwrap();
    h.state_mut().command("scale.steps", &json!({"n": 6})).unwrap();
    let saved = || serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&prefs).unwrap()).unwrap()["colours"].clone();
    assert_eq!(saved(), json!(6));
    // Failed again, then another window saves its own: moving breaks here doesn't write over it, nor does asking for
    // the same number again (the other window's is newer).
    std::fs::remove_file(&prefs).unwrap();
    std::fs::create_dir(&prefs).unwrap();
    assert!(h.state_mut().command("scale.steps", &json!({"n": 5})).is_err());
    std::fs::remove_dir(&prefs).unwrap();
    let mut other = harness(Start { prefs: Some(prefs.clone()), ..Start::default() });
    other.state_mut().command("scale.steps", &json!({"n": 10})).unwrap();
    let mut breaks = h.state().session().breaks();
    breaks[0] -= 0.5;
    h.state_mut().command("scale.breaks", &json!({"breaks": breaks})).unwrap();
    assert_eq!(saved(), json!(10));
    h.state_mut().command("scale.steps", &json!({"n": 5})).unwrap();
    assert_eq!(saved(), json!(10));
    // The file unreadable when the save failed (what it held unknown then): a count another window saved meanwhile
    // stays too. (Not where permissions don't stop reading, as for root.)
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&prefs, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&prefs).is_err() {
            assert!(h.state_mut().command("scale.steps", &json!({"n": 7})).is_err());
            std::fs::set_permissions(&prefs, std::fs::Permissions::from_mode(0o644)).unwrap();
            other.state_mut().command("scale.steps", &json!({"n": 12})).unwrap();
            h.state_mut().command("scale.steps", &json!({"n": 7})).unwrap();
            assert_eq!(saved(), json!(12));
        }
        std::fs::set_permissions(&prefs, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_colour_count_not_saved_while_the_settings_could_not_be_read_does_not_overwrite_a_newer_one() {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("colours-unread");
        let prefs = dir.join("prefs.json");
        std::fs::write(&prefs, "{}").unwrap();
        // Unreadable from the start: what it holds was never known here. (Not where permissions don't stop reading,
        // as for root.)
        std::fs::set_permissions(&prefs, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&prefs).is_err() {
            let mut h = harness(Start { prefs: Some(prefs.clone()), ..Start::default() });
            assert!(h.state_mut().command("scale.steps", &json!({"n": 7})).is_err());
            std::fs::set_permissions(&prefs, std::fs::Permissions::from_mode(0o644)).unwrap();
            let mut other = harness(Start { prefs: Some(prefs.clone()), ..Start::default() });
            other.state_mut().command("scale.steps", &json!({"n": 12})).unwrap();
            h.state_mut().command("scale.steps", &json!({"n": 7})).unwrap();
            let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&prefs).unwrap()).unwrap();
            assert_eq!(saved["colours"], json!(12));
        }
        std::fs::set_permissions(&prefs, std::fs::Permissions::from_mode(0o644)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn the_inspector_makes_temperatures_past_a_threshold_transparent_and_keeps_the_choice() {
    let dir = temp_dir("transparent-ui");
    let prefs = dir.join("prefs.json");
    let start = || Start { file: Some(radiometric(&dir)), prefs: Some(prefs.clone()), ..Start::default() };
    let mut h = harness(start());
    settle(&mut h);
    h.run_steps(10);
    let thresholds = |h: &Harness<'_, App>| (h.state().session().view().below, h.state().session().view().above);
    assert_eq!(thresholds(&h), (None, None));
    assert!(h.get_by_label("Transparent above temperature").accesskit_node().is_disabled(), "off: the field waits");
    // Switched on: a quarter of the range in from the top.
    let (lo, hi) = h.state().session().view().range;
    h.get_by_label("Transparent above").click();
    h.run_steps(3);
    let above = thresholds(&h).1.unwrap();
    assert!((above - (hi - (hi - lo) / 4.0)).abs() < 0.01, "{above} in {lo}…{hi}");
    // Typed; then the other one, which can't pass it.
    h.get_by_label("Transparent above temperature").click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label("Transparent above temperature").type_text(&format!("{:.1}", hi - 1.0));
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!((thresholds(&h).1.unwrap() - (hi - 1.0)).abs() < 0.06);
    h.get_by_label("Transparent below").click();
    h.run_steps(3);
    let (b, a) = thresholds(&h);
    assert!(b.unwrap() < a.unwrap());
    // Saved once let go, and back at the next start.
    let saved = || serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&prefs).unwrap()).unwrap();
    assert!(saved()["transparentAbove"].as_f64().is_some_and(|v| (v - f64::from(hi - 1.0)).abs() < 0.06), "{}", saved());
    let mut again = harness(start());
    again.run_steps(3);
    assert_eq!(thresholds(&again), thresholds(&h));
    // Off again: the field keeps its value, switched on it comes back there.
    h.get_by_label("Transparent above").click();
    h.run_steps(3);
    assert_eq!(thresholds(&h).1, None);
    assert_eq!(saved()["transparentAbove"], json!(null));
    h.get_by_label("Transparent above").click();
    h.run_steps(3);
    assert_eq!(thresholds(&h).1, a);
    // Dragging its field changes the picture each frame, and the setting is saved once let go.
    let field = h.get_by_label("Transparent above temperature").rect().center();
    let saved_above = || saved()["transparentAbove"].as_f64();
    let before = saved_above();
    h.hover_at(field);
    h.run_steps(1);
    h.drag_at(field);
    h.run_steps(1);
    for i in 1..=6 {
        h.hover_at(field + egui::vec2(-4.0 * i as f32, 0.0));
        h.run_steps(1);
    }
    let dragged = thresholds(&h).1;
    assert_ne!(dragged, a, "the drag moved it");
    assert_eq!(saved_above(), before, "not saved while held");
    h.drop_at(field + egui::vec2(-24.0, 0.0));
    h.run_steps(2);
    let after = thresholds(&h).1.map(f64::from);
    assert!(saved_above().zip(after).is_some_and(|(s, v)| (s - v).abs() < 1e-3), "{:?} {after:?}", saved_above());
    // A colour scale pasted: its colours and thresholds are kept too.
    let text = r#"{"cmd":"scale.set","params":{"low":0,"high":40,"colours":6,"below":5,"above":null}}"#;
    h.state_mut().command("edit.paste", &json!({ "text": text })).unwrap();
    assert_eq!(
        (saved()["colours"].clone(), saved()["transparentBelow"].clone(), saved()["transparentAbove"].clone()),
        (json!(6), json!(5.0), json!(null))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_saved_jpeg_shows_the_canvas_where_the_picture_is_transparent() {
    let dir = temp_dir("transparent-jpeg");
    let mut h = harness(Start { file: Some(radiometric(&dir)), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("ui.theme", &json!({"mode": "light"})).unwrap();
    h.run_steps(2);
    // Everything transparent but the hottest few pixels.
    let stats = h.state().session().doc().unwrap().t.stats().unwrap();
    h.state_mut().command("scale.transparent", &json!({"below": stats.max - 0.01})).unwrap();
    h.run_steps(2);
    let out = dir.join("out.jpg");
    h.state_mut().command("export.render", &json!({ "path": out })).unwrap();
    let img = image::open(&out).unwrap().to_rgb8();
    let canvas = planck_ui_egui::theme::tokens(&h.ctx).canvas;
    let px = img.get_pixel(0, 0).0;
    assert!(px.iter().zip([canvas.r(), canvas.g(), canvas.b()]).all(|(&a, b)| a.abs_diff(b) < 12), "{px:?} not the canvas {canvas:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn thresholds_from_a_script_are_saved_at_once_and_a_failed_save_is_tried_again() {
    let dir = temp_dir("transparent-script");
    let prefs = dir.join("prefs.json");
    let mut h = harness(Start { file: Some(radiometric(&dir)), prefs: Some(prefs.clone()), ..Start::default() });
    settle(&mut h);
    let saved = || serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&prefs).unwrap()).unwrap()["transparentAbove"].clone();
    // A pointer button held (not on a threshold's field): a script's change is saved all the same.
    h.drag_at(egui::pos2(300.0, 300.0));
    h.run_steps(1);
    h.state_mut().command("scale.transparent", &json!({"above": 30})).unwrap();
    assert_eq!(saved(), json!(30.0));
    h.drop_at(egui::pos2(300.0, 300.0));
    h.run_steps(1);
    // The file can't be written: the command says so; asked the same again once it can, it is saved.
    std::fs::remove_file(&prefs).unwrap();
    std::fs::create_dir(&prefs).unwrap();
    assert!(h.state_mut().command("scale.transparent", &json!({"above": 31})).is_err());
    std::fs::remove_dir(&prefs).unwrap();
    h.state_mut().command("scale.transparent", &json!({"above": 31})).unwrap();
    assert_eq!(saved(), json!(31.0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_threshold_saved_at_once_ends_a_drags_save_and_quitting_tries_a_failed_save_once_more() {
    let dir = temp_dir("transparent-quit");
    let prefs = dir.join("prefs.json");
    let start = || Start { file: Some(radiometric(&dir)), prefs: Some(prefs.clone()), ..Start::default() };
    let mut h = harness(start());
    settle(&mut h);
    let saved = || serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&prefs).unwrap()).unwrap()["transparentAbove"].clone();
    h.state_mut().command("scale.transparent", &json!({"above": 30})).unwrap();
    h.run_steps(3);
    // A drag of the field puts its save off; a script then sets the threshold, saved at once; another window saves
    // its own. Letting go writes nothing over it.
    let field = h.get_by_label("Transparent above temperature").rect().center();
    h.hover_at(field);
    h.run_steps(1);
    h.drag_at(field);
    h.run_steps(1);
    for i in 1..=4 {
        h.hover_at(field + egui::vec2(-4.0 * i as f32, 0.0));
        h.run_steps(1);
    }
    h.state_mut().command("scale.transparent", &json!({"above": 25})).unwrap();
    assert_eq!(saved(), json!(25.0));
    let mut other = harness(start());
    other.state_mut().command("scale.transparent", &json!({"above": 35})).unwrap();
    h.drop_at(field);
    h.run_steps(2);
    assert_eq!(saved(), json!(35.0));
    // A save that failed is tried once more on quitting.
    std::fs::remove_file(&prefs).unwrap();
    std::fs::create_dir(&prefs).unwrap();
    assert!(h.state_mut().command("scale.transparent", &json!({"above": 28})).is_err());
    std::fs::remove_dir(&prefs).unwrap();
    h.state_mut().command("ui.quit", &json!(null)).unwrap();
    // The thresholds are part of the analysis too: quitting asks first.
    // A frame to ask, one for the question to show.
    h.run_steps(3);
    h.get_by_role_and_label(Role::Button, "Don't save").click();
    h.run_steps(1);
    assert_eq!(saved(), json!(28.0));
    // Likewise when the window is closed by its close button; a newer value from another window stays.
    std::fs::remove_file(&prefs).unwrap();
    std::fs::create_dir(&prefs).unwrap();
    let mut h = harness(start());
    h.run_steps(2);
    assert!(h.state_mut().command("scale.transparent", &json!({"above": 27})).is_err());
    std::fs::remove_dir(&prefs).unwrap();
    h.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
    // A frame to ask, one for the question to show.
    h.run_steps(3);
    h.get_by_role_and_label(Role::Button, "Don't save").click();
    h.run_steps(1);
    assert_eq!(saved(), json!(27.0));
    h.state_mut().command("scale.transparent", &json!({"above": 26})).unwrap();
    std::fs::remove_file(&prefs).unwrap();
    std::fs::create_dir(&prefs).unwrap();
    assert!(h.state_mut().command("scale.transparent", &json!({"above": 24})).is_err());
    std::fs::remove_dir(&prefs).unwrap();
    other.state_mut().command("scale.transparent", &json!({"above": 33})).unwrap();
    h.state_mut().command("ui.quit", &json!(null)).unwrap();
    // A frame to ask, one for the question to show.
    h.run_steps(3);
    h.get_by_role_and_label(Role::Button, "Don't save").click();
    h.run_steps(1);
    assert_eq!(saved(), json!(33.0), "the other window's newer value stays");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn uncertainties_are_typed_in_the_parameters_card_and_shown_as_a_map() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    h.get_by_role_and_label(Role::Tab, "Measure").click();
    h.run_steps(2);
    // Off by default: no Uncertainty group, no ± column, until shown from the View tab.
    assert!(h.query_by_role_and_label(Role::Button, "Uncertainty\nmap").is_none(), "hidden by default");
    assert!(h.query_by_label("Uncertainty of the emissivity").is_none(), "no ± column");
    h.get_by_role_and_label(Role::Tab, "View").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Uncertainty").click();
    h.run_steps(2);
    assert!(h.state().uncertainty_shown());
    h.get_by_role_and_label(Role::Tab, "Measure").click();
    h.run_steps(2);
    // Nothing given: no map, nothing to clear.
    assert!(h.get_by_role_and_label(Role::Button, "Uncertainty\nmap").accesskit_node().is_disabled());
    assert!(h.get_by_role_and_label(Role::Button, "No uncertainties").accesskit_node().is_disabled());
    // Typed into the emissivity's ± field.
    // The Measure tab is wider than this window: its end scrolled into view first.
    h.hover_at(egui::pos2(600.0, 100.0));
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(-400.0, 0.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(3);
    assert!(h.get_by_role_and_label(Role::Button, "Uncertainties…").rect().center().x < 1200.0, "scrolled into view");
    h.get_by_role_and_label(Role::Button, "Uncertainties…").click();
    // The card scrolls into view over a few frames.
    h.run_steps(6);
    h.get_by_label("Uncertainty of the emissivity").click();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label("Uncertainty of the emissivity").type_text("0.02");
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(h.state().session().uncertainties().emissivity, 0.02);
    // A spot's reading shows its uncertainty.
    h.state_mut().command("measure.add", &json!({"items": [{"shape": [40, 30], "name": "Wall"}]})).unwrap();
    h.run_steps(2);
    let b = h.state().session().reading_uncertainty(0).unwrap();
    let shown = format!("± {:.2} K", b.mean.combined_k);
    assert!(h.query_all_by_label_contains(&shown).count() > 0, "{shown}");
    // The map, on and off; cleared, nothing is propagated.
    h.get_by_role_and_label(Role::Button, "Uncertainty\nmap").click();
    h.run_steps(2);
    assert!(h.state().session().view().uncertainty_map);
    assert!(h.query_all_by_label("Uncertainty map").count() > 0, "the legend");
    h.get_by_role_and_label(Role::Button, "No uncertainties").click();
    h.run_steps(2);
    assert!(h.state().session().uncertainties().is_empty() && !h.state().session().view().uncertainty_map);
}

#[test]
fn leaving_a_changed_analysis_asks_first() {
    let dir = temp_dir("unsaved");
    let (a, b) = (dir.join("a.png"), dir.join("b.png"));
    png16(&a, 20.0);
    png16(&b, 30.0);
    let side = planck_engine::analysis::sidecar_path(&a);
    let open = |h: &Harness<'_, App>| h.state().session().doc().map(|d| d.path.clone());
    let mut h = harness(Start { file: Some(a.clone()), ..Start::default() });
    settle(&mut h);
    // Unchanged: no question.
    h.key_press(Key::ArrowRight);
    settle(&mut h);
    assert_eq!(open(&h), Some(b.clone()));
    h.key_press(Key::ArrowLeft);
    settle(&mut h);
    assert_eq!(open(&h), Some(a.clone()));

    // Changed, then Cancel: stays, nothing written.
    h.state_mut().command("measure.add", &json!({"items": [{"shape": "2,2", "name": "Here"}]})).unwrap();
    h.run_steps(2);
    assert!(h.query_by_label("● unsaved").is_some());
    // ← at the first file stays on it: nothing to ask.
    h.key_press(Key::ArrowLeft);
    h.run_steps(3);
    assert!(h.query_by_label("Save the analysis?").is_none());
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    assert!(h.query_by_label("Save the analysis?").is_some());
    h.get_by_role_and_label(Role::Button, "Cancel").click();
    h.run_steps(2);
    assert!(h.query_by_label("Save the analysis?").is_none());
    assert_eq!(open(&h), Some(a.clone()));
    assert!(!side.exists());

    // Save: written beside it, then on to the next file; back again, the measurement is there.
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Save").click();
    settle(&mut h);
    assert!(side.is_file());
    assert_eq!(open(&h), Some(b.clone()));
    h.key_press(Key::ArrowLeft);
    settle(&mut h);
    assert_eq!(open(&h), Some(a.clone()));
    assert!(h.state().session().doc().unwrap().measurements.iter().any(|m| m.display_label() == "Here"));
    assert!(h.query_by_label("● unsaved").is_none());

    // Don't save: the change goes, the file saved before stays as it was.
    let saved = std::fs::read(&side).unwrap();
    h.state_mut().command("measure.remove", &json!({"name": "Here"})).unwrap();
    h.key_press(Key::ArrowRight);
    // A frame to ask, one for the question to show.
    h.run_steps(3);
    h.get_by_role_and_label(Role::Button, "Don't save").click();
    settle(&mut h);
    assert_eq!(open(&h), Some(b));
    assert_eq!(std::fs::read(&side).unwrap(), saved);

    // Ctrl+S saves with no question.
    h.state_mut().command("measure.add", &json!({"items": [{"shape": "1,1"}]})).unwrap();
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::S);
    h.run_steps(2);
    assert!(planck_engine::analysis::sidecar_path(&dir.join("b.png")).is_file());
    assert!(!h.state().session().unsaved());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn in_a_browser_the_analysis_is_downloaded_and_given_back() {
    let mut h = harness(Start { browser: true, ..Start::default() });
    h.run_steps(2);
    let data = std::fs::read(testfile("flir_c2.jpg")).unwrap();
    h.state_mut().open_files(vec![("flir_c2.jpg".to_owned(), data.clone())]);
    settle(&mut h);
    h.state_mut().command("measure.add", &json!({"items": [{"shape": "5,5", "name": "Here"}]})).unwrap();
    // Ctrl+S downloads it, under the name it is looked for by.
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::S);
    h.run_steps(2);
    let downloads = h.state_mut().take_downloads();
    let [d] = downloads.as_slice() else { panic!("one download: {}", downloads.len()) };
    assert_eq!(d.name, "flir_c2.jpg.planck.json");
    assert!(h.state().session().status.contains("save again"), "{}", h.state().session().status);
    assert!(!h.state().session().unsaved());
    // Given back renamed, as a browser does when the name is taken, with the image: applied.
    let mut h = harness(Start { browser: true, ..Start::default() });
    h.run_steps(2);
    h.state_mut().open_files(vec![("flir_c2.jpg".to_owned(), data), ("flir_c2.jpg.planck (1).json".to_owned(), d.bytes.clone())]);
    settle(&mut h);
    assert!(h.state().session().doc().unwrap().measurements.iter().any(|m| m.display_label() == "Here"));
    // A change, then leaving: the question offers a download, not a place to choose.
    h.state_mut().command("measure.remove", &json!({"name": "Here"})).unwrap();
    h.state_mut().command("ui.quit", &json!(null)).ok();
    h.run_steps(3);
    assert!(h.query_by_label("Save the analysis?").is_none(), "a browser closes the tab instead");
    h.state_mut().open_files(vec![("other.png".to_owned(), Vec::new())]);
    h.run_steps(3);
    assert!(h.query_all_by_role_and_label(Role::Button, "Download").count() == 1);
    assert!(h.query_by_label("Save as…").is_none());
}

#[test]
fn a_saved_analysis_is_not_kept_as_a_preference() {
    let dir = temp_dir("analysis-prefs");
    let prefs = dir.join("prefs.json");
    let (a, b) = (dir.join("a.png"), dir.join("b.png"));
    png16(&a, 20.0);
    png16(&b, 30.0);
    std::fs::write(&prefs, "{}").unwrap();
    // b.png's analysis: its own colours and a threshold.
    let mut h = harness(Start { file: Some(b.clone()), prefs: Some(dir.join("other.json")), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("scale.steps", &json!({"n": 5})).unwrap();
    h.state_mut().command("scale.transparent", &json!({"below": 25})).unwrap();
    h.state_mut().command("analysis.save", &json!(null)).unwrap();
    // Opened in a window that keeps its settings: shown, but not kept.
    let mut h = harness(Start { file: Some(a), prefs: Some(prefs.clone()), ..Start::default() });
    settle(&mut h);
    h.key_press(Key::ArrowRight);
    settle(&mut h);
    assert_eq!(h.state().session().doc().unwrap().path, b);
    assert_eq!(h.state().session().view().colours, 5);
    let kept = std::fs::read_to_string(&prefs).unwrap();
    assert!(!kept.contains("\"colours\": 5") && !kept.contains("25"), "{kept}");
    // Its strip entry clicked again changes nothing, and asks nothing.
    h.state_mut().command("measure.add", &json!({"items": [{"shape": "1,1"}]})).unwrap();
    h.state_mut().command("file.openAt", &json!({"index": 1})).unwrap();
    h.run_steps(3);
    assert!(h.query_by_label("Save the analysis?").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn applying_an_analysis_over_changes_asks_first() {
    let dir = temp_dir("analysis-apply-asks");
    let file = radiometric(&dir);
    let mut h = harness(Start { browser: true, ..Start::default() });
    h.state_mut().open_files(vec![("r.jpg".to_owned(), std::fs::read(&file).unwrap())]);
    settle(&mut h);
    h.state_mut().command("analysis.save", &json!(null)).unwrap();
    let sidecar = h.state_mut().take_downloads().pop().unwrap();
    let spots = |h: &Harness<'_, App>| h.state().session().doc().unwrap().measurements.len();
    let before = spots(&h);
    h.state_mut().command("measure.add", &json!({"items": [{"shape": "1,1", "name": "Mine"}]})).unwrap();
    // The analysis picked alone would replace the spot: asked first; Cancel keeps it.
    h.state_mut().open_files(vec![(sidecar.name.clone(), sidecar.bytes.clone())]);
    h.run_steps(3);
    h.get_by_role_and_label(Role::Button, "Cancel").click();
    h.run_steps(3);
    assert_eq!(spots(&h), before + 1);
    // Don't save: applied.
    h.state_mut().open_files(vec![(sidecar.name.clone(), sidecar.bytes)]);
    h.run_steps(3);
    h.get_by_role_and_label(Role::Button, "Don't save").click();
    h.run_steps(3);
    assert_eq!(spots(&h), before, "{}", h.state().session().status);
    assert!(!h.state().session().unsaved());
    // Back to the file's own asks too.
    h.state_mut().command("measure.add", &json!({"items": [{"shape": "1,1", "name": "Mine"}]})).unwrap();
    h.state_mut().command("analysis.revert", &json!(null)).unwrap();
    h.run_steps(3);
    assert!(h.query_by_label("Save the analysis?").is_some());
    h.get_by_role_and_label(Role::Button, "Cancel").click();
    h.run_steps(3);
    assert_eq!(spots(&h), before + 1);
}

/// A drag with keys held (Shift, Ctrl…), from `from` to `to`.
fn drag_with(h: &mut Harness<'_, App>, from: egui::Pos2, to: egui::Pos2, keys: egui::Modifiers) {
    h.event_modifiers(egui::Event::PointerMoved(from), keys);
    h.run_steps(1);
    h.event_modifiers(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: keys }, keys);
    h.run_steps(1);
    for i in 1..=6 {
        h.event_modifiers(egui::Event::PointerMoved(from + (to - from) * (i as f32 / 6.0)), keys);
        h.run_steps(1);
    }
    h.event_modifiers(egui::Event::PointerButton { pos: to, button: egui::PointerButton::Primary, pressed: false, modifiers: keys }, keys);
    h.run_steps(2);
}

#[test]
fn a_polygon_closes_on_its_first_corner_and_drags_by_a_corner_or_an_edge() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    let count = |h: &Harness<'_, App>| h.state().session().doc().unwrap().measurements.len();
    h.get_by_role_and_label(Role::Tab, "Measure").click();
    h.run_steps(2);
    h.key_press(Key::G);
    h.run_steps(2);
    let corners = [egui::pos2(300.0, 320.0), egui::pos2(520.0, 340.0), egui::pos2(560.0, 470.0), egui::pos2(330.0, 450.0)];
    // Two corners and Enter: too few, drawing goes on.
    for p in &corners[..2] {
        click_at(&mut h, *p);
        h.run_steps(2);
    }
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(count(&h), 0);
    // Two corners more, then a click on the first closes it.
    for p in &corners[2..] {
        click_at(&mut h, *p);
        h.run_steps(2);
    }
    click_at(&mut h, corners[0] + egui::vec2(3.0, 2.0));
    h.run_steps(2);
    let doc = h.state().session().doc().unwrap();
    assert_eq!(doc.measurements.len(), 1);
    let planck_thermogram::Shape::Polygon { points } = doc.measurements[0].shape.clone() else { panic!("{:?}", doc.measurements[0].shape) };
    assert_eq!(points.len(), 4, "closed on the first corner, adding none");
    assert_eq!(doc.measurements[0].display_label(), "Pg1");
    assert!(doc.measurements[0].read(&doc.t).is_some());
    assert_eq!(h.state().selected(), Some(0));
    assert!(!plot_shown(&mut h, "Pg1"), "a region has no profile");
    // The tool stays; Esc goes back to Select, and a click inside draws nothing more.
    assert_eq!(h.state().tool(), "polygon");
    h.key_press(Key::Escape);
    h.run_steps(2);
    click_at(&mut h, egui::pos2(430.0, 400.0));
    h.run_steps(2);
    assert_eq!(count(&h), 1);
    // A corner dragged moves only it; an edge dragged moves all of it.
    let at = |h: &Harness<'_, App>| h.state().session().doc().unwrap().measurements[0].shape.points().unwrap();
    let before = at(&h);
    drag(&mut h, corners[2], corners[2] + egui::vec2(40.0, 10.0));
    let after = at(&h);
    assert!(after[2].0 > before[2].0 && after[0] == before[0] && after[1] == before[1] && after[3] == before[3], "{before:?} → {after:?}");
    let mid = corners[0] + (corners[1] - corners[0]) / 2.0;
    drag(&mut h, mid, mid + egui::vec2(-30.0, 20.0));
    let moved = at(&h);
    let d = |k: usize| (moved[k].0 - after[k].0, moved[k].1 - after[k].1);
    assert!(d(0).0 < 0.0 && d(0).1 > 0.0, "{after:?} → {moved:?}");
    assert!((0..4).all(|k| (d(k).0 - d(0).0).abs() < 1e-3 && (d(k).1 - d(0).1).abs() < 1e-3), "the same shape");
    // A double-click on the first corner, its clicks in frames of their own as a hand makes them: the first closes
    // the polygon, the second adds no spot.
    h.state_mut().command("ui.drawPolygon", &json!(null)).unwrap();
    let low = [egui::pos2(300.0, 500.0), egui::pos2(400.0, 520.0), egui::pos2(350.0, 580.0)];
    for p in &low {
        click_at(&mut h, *p);
        h.run_steps(2);
    }
    // One frame (0.25 s) apart: within egui's double-click time.
    h.event(egui::Event::PointerMoved(low[0]));
    h.run_steps(1);
    for _ in 0..2 {
        for pressed in [true, false] {
            h.input_mut().events.push(egui::Event::PointerButton {
                pos: low[0],
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        h.run_steps(1);
    }
    h.run_steps(1);
    let kinds: Vec<_> = h.state().session().doc().unwrap().measurements.iter().map(|m| m.shape.prefix()).collect();
    assert_eq!(kinds, ["Pg", "Pg"], "no spot");
    h.state_mut().command("measure.remove", &json!({ "index": 1 })).unwrap();
    // A double-click ends one too.
    h.state_mut().command("ui.drawPolygon", &json!(null)).unwrap();
    for p in &corners[..2] {
        click_at(&mut h, *p + egui::vec2(0.0, 60.0));
        h.run_steps(2);
    }
    double_click_at(&mut h, corners[2] + egui::vec2(0.0, 40.0));
    let shape = h.state().session().doc().unwrap().measurements[1].shape.clone();
    assert!(matches!(shape, planck_thermogram::Shape::Polygon { ref points } if points.len() == 3), "{shape:?}");
}

#[test]
fn an_ellipse_is_added_or_drawn_and_resized_by_its_box() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    h.get_by_role_and_label(Role::Tab, "Measure").click();
    h.run_steps(2);
    h.state_mut().command("measure.addEllipse", &json!(null)).unwrap();
    h.run_steps(2);
    let doc = h.state().session().doc().unwrap();
    assert!(matches!(doc.measurements[0].shape, planck_thermogram::Shape::Ellipse { .. }), "{:?}", doc.measurements[0].shape);
    assert_eq!(doc.measurements[0].display_label(), "El1");
    h.state_mut().command("measure.remove", &json!({ "index": 0 })).unwrap();
    h.run_steps(2);
    // Ctrl+Shift+drag draws one; Shift+drag still a box.
    let keys = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
    let (a, b) = (egui::pos2(320.0, 330.0), egui::pos2(520.0, 450.0));
    drag_with(&mut h, a, b, keys);
    drag_with(&mut h, egui::pos2(560.0, 330.0), egui::pos2(620.0, 380.0), egui::Modifiers::SHIFT);
    let doc = h.state().session().doc().unwrap();
    let kinds: Vec<_> = doc.measurements.iter().map(|m| m.shape.prefix()).collect();
    assert_eq!(kinds, ["El", "Bx"]);
    let planck_thermogram::Shape::Ellipse { x1, y1, x2, y2 } = doc.measurements[0].shape else { unreachable!() };
    assert!(x2 - x1 > 5.0 && y2 - y1 > 3.0, "{x1},{y1} {x2},{y2}");
    // Its box's corner resizes it; the opposite corner stays.
    drag(&mut h, b, b + egui::vec2(-60.0, -30.0));
    let planck_thermogram::Shape::Ellipse { x1: nx1, y1: ny1, x2: nx2, y2: ny2 } = h.state().session().doc().unwrap().measurements[0].shape else {
        unreachable!()
    };
    assert_eq!((nx1, ny1), (x1, y1));
    assert!(nx2 < x2 && ny2 < y2, "{x2},{y2} → {nx2},{ny2}");
}

#[test]
fn a_polygon_off_the_canvas_is_not_grabbed_by_its_label() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    // At the image's right edge; zoomed in about the middle, it lies right of the canvas.
    h.state_mut().command("measure.add", &json!({ "items": [{ "shape": {"polygon": [[74, 20], [79.5, 20], [79.5, 30]]}, "name": "Far" }] })).unwrap();
    let zoomed = |h: &mut Harness<'_, App>| {
        h.state_mut().command("ui.fit", &json!(null)).unwrap();
        for _ in 0..4 {
            h.state_mut().command("ui.zoomIn", &json!(null)).unwrap();
            h.run_steps(1);
        }
        h.run_steps(1);
    };
    let before = h.state().session().doc().unwrap().measurements[0].shape.clone();
    // Drags across the canvas's right part, where its label would be pushed in: each pans, the polygon stays.
    for x in (620..=700).step_by(40) {
        for y in (165..=205).step_by(20) {
            zoomed(&mut h);
            let at = egui::pos2(x as f32, y as f32);
            drag(&mut h, at, at - egui::vec2(60.0, -30.0));
            assert_eq!(h.state().session().doc().unwrap().measurements[0].shape, before, "a drag from {at:?}");
        }
    }
}

#[test]
fn the_magic_wand_adds_the_clicked_region_and_spots_are_found() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("ui.strip", &json!({ "on": false })).unwrap();
    h.run_steps(2);
    let count = |h: &Harness<'_, App>| h.state().session().doc().unwrap().measurements.len();
    let n = count(&h);
    // The canvas's middle (as in the selection test).
    let pane = h.get_by_label("Image").rect();
    let ribbon_bottom = h.get_by_role_and_label(Role::Button, "Fit").rect().bottom() + 20.0;
    let at = egui::pos2((TOOL_PANE + pane.left() - 12.0) / 2.0, (ribbon_bottom + 800.0 - 26.0) / 2.0);
    // From the Measure tab: the wand on, a click adds a polygon there.
    h.get_by_label("Measure").click();
    h.run_steps(2);
    h.get_by_label("Wand tolerance");
    h.state_mut().command("ui.wand", &json!({ "on": true, "tolerance": 3 })).unwrap();
    h.run_steps(1);
    click_at(&mut h, at);
    h.run_steps(2);
    assert_eq!(count(&h), n + 1, "{}", h.state().session().status);
    let doc = h.state().session().doc().unwrap();
    let added = doc.measurements.last().unwrap();
    assert!(matches!(added.shape, planck_thermogram::measure::Shape::Polygon { .. }), "{added:?}");
    assert!(added.label.starts_with("Pg"));
    // The region holds the clicked pixel's temperature, and all within ±3 K of it.
    let r = added.read(&doc.t).unwrap();
    assert!(r.max - r.min <= 6.0 + 1e-3, "{r:?}");
    // A second click adds another (the wand stays on); the clicks select nothing.
    click_at(&mut h, at + egui::vec2(0.0, 30.0));
    h.run_steps(2);
    assert_eq!(count(&h), n + 2);
    assert_eq!(h.state().selected(), None);
    // Esc stops it: a click selects again and adds nothing.
    h.key_press(Key::Escape);
    h.run_steps(2);
    click_at(&mut h, at);
    h.run_steps(2);
    assert_eq!(count(&h), n + 2);
    // Starting to draw stops the wand too.
    h.state_mut().command("ui.wand", &json!({ "on": true })).unwrap();
    h.state_mut().command("ui.drawPolygon", &json!(null)).unwrap();
    h.run_steps(1);
    h.key_press(Key::Escape);
    h.run_steps(1);
    click_at(&mut h, at + egui::vec2(40.0, 0.0));
    h.run_steps(2);
    assert_eq!(count(&h), n + 2);
    // The ribbon's spot buttons add the hottest and coldest regions.
    h.get_by_role_and_label(Role::Button, "Hot spots").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Cold spots").click();
    h.run_steps(2);
    let labels: Vec<String> = h.state().session().doc().unwrap().measurements.iter().map(|m| m.display_label()).collect();
    assert!(labels.iter().any(|l| l == "Hot1") && labels.iter().any(|l| l == "Cold1"), "{labels:?} {}", h.state().session().status);
    // The visible photo shown: the wand stops (it can't add there), and stays off back on the thermal image.
    let n = count(&h);
    h.state_mut().command("ui.wand", &json!({ "on": true })).unwrap();
    h.state_mut().command("view.mode", &json!({ "mode": "visible" })).unwrap();
    h.run_steps(2);
    h.state_mut().command("view.mode", &json!({ "mode": "thermal" })).unwrap();
    h.run_steps(2);
    click_at(&mut h, at);
    h.run_steps(2);
    assert_eq!(count(&h), n);
    // Bad parameters are refused.
    assert!(h.state_mut().command("ui.wand", &json!({ "tolerance": -1 })).is_err());
    assert!(h.state_mut().command("ui.wand", &json!({ "on": "yes" })).is_err());
}

#[test]
fn a_traced_region_keeps_its_holes_when_a_corner_is_dragged_and_the_wand_stops_off_the_thermal_image() {
    // 16×10 at 20 °C with a 35 °C block (2..=9, 2..=6) holding a hot pixel: the wand's region has a hole.
    let file = temp_dir("wand-corner").join("w.tiff");
    let c = |x: usize, y: usize| match (x, y) {
        (5, 4) => 50.0,
        (2..=9, 2..=6) => 35.0,
        _ => 20.0,
    };
    let t = planck_thermogram::Thermogram::new(16, 10, (0..160).map(|i| c(i % 16, i / 16)).collect(), planck_thermogram::SourceFormat::Tiff).unwrap();
    planck_thermogram::plain::write_tiff(&t, &file).unwrap();
    let mut h = harness(Start { file: Some(file), ..Start::default() });
    settle(&mut h);
    // Where thermal pixels are on screen: from a polygon drawn by clicks.
    h.state_mut().command("ui.drawPolygon", &json!(null)).unwrap();
    let clicks = [egui::pos2(300.0, 300.0), egui::pos2(600.0, 320.0), egui::pos2(450.0, 500.0)];
    for p in clicks {
        click_at(&mut h, p);
        h.run_steps(2);
    }
    h.key_press(Key::Enter);
    h.run_steps(2);
    let drawn = h.state().session().doc().unwrap().measurements.last().unwrap().shape.points().unwrap();
    let scale = (clicks[1].x - clicks[0].x) / (drawn[1].0 - drawn[0].0);
    let screen = |(x, y): (f32, f32)| clicks[0] + egui::vec2(x - drawn[0].0, y - drawn[0].1) * scale;
    h.state_mut().command("measure.remove", &json!({ "name": "Pg1" })).unwrap();
    // The wand on the block; a double-click there adds one region, not two.
    h.state_mut().command("ui.wand", &json!({ "on": true })).unwrap();
    let block = screen((3.5, 3.5));
    // Its two clicks a frame apart (0.25 s, within egui's 0.3 s for a double-click), as a hand makes them.
    h.event(egui::Event::PointerMoved(block));
    h.run_steps(1);
    for _ in 0..2 {
        for pressed in [true, false] {
            h.input_mut().events.push(egui::Event::PointerButton {
                pos: block,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        h.run_steps(1);
    }
    h.run_steps(1);
    let count = |h: &Harness<'_, App>| h.state().session().doc().unwrap().measurements.len();
    assert_eq!(count(&h), 1, "{} {:?}", h.state().session().status, h.state().session().doc().unwrap().measurements);
    let reading = |h: &Harness<'_, App>| {
        let d = h.state().session().doc().unwrap();
        d.measurements[0].read(&d.t).unwrap()
    };
    assert_eq!((reading(&h).max, reading(&h).min), (35.0, 35.0), "the hot pixel is a hole");
    // Its top-left corner (2, 2) is passed more than once (out to the hole and back): dragged, all those go.
    h.key_press(Key::Escape);
    h.run_steps(1);
    let points = |h: &Harness<'_, App>| h.state().session().doc().unwrap().measurements[0].shape.points().unwrap();
    let copies = points(&h).iter().filter(|&&p| p == (2.0, 2.0)).count();
    assert!(copies > 1, "{:?}", points(&h));
    drag(&mut h, screen((2.0, 2.0)), screen((2.0, 2.0)) + egui::vec2(-scale * 1.4, 0.0));
    let moved = points(&h);
    assert_eq!(moved.iter().filter(|&&p| p == (2.0, 2.0)).count(), 0, "{moved:?}");
    let at = moved[0];
    assert_eq!(moved.iter().filter(|&&p| p == at).count(), copies, "{moved:?}");
    // The hole stays out: the hot pixel isn't read, the bridges still not drawn.
    assert_eq!(reading(&h).max, 35.0);
    assert!(planck_thermogram::measure::drawn_sides(&moved).len() >= 2);
    // The wand on, then the visible photo shown (no photo here, so the thermal mode can't change): the wand stops
    // where it can't add; its button off always works.
    h.state_mut().command("ui.wand", &json!({ "on": true })).unwrap();
    assert!(h.state_mut().command("ui.wand", &json!({ "on": false })).is_ok());
}

#[test]
fn the_wand_waits_while_a_folder_search_looks_and_stays_chosen() {
    // A thermogram, and after it in the folder a file that only looks like one.
    let dir = temp_dir("wand-search");
    let t = planck_thermogram::Thermogram::new(16, 10, vec![20.0; 160], planck_thermogram::SourceFormat::Tiff).unwrap();
    planck_thermogram::plain::write_tiff(&t, &dir.join("a.tiff")).unwrap();
    std::fs::write(dir.join("b.tiff"), b"not a thermogram").unwrap();
    let mut h = harness(Start { file: Some(dir.join("a.tiff")), ..Start::default() });
    settle(&mut h);
    let wand_adds = |h: &mut Harness<'_, App>| {
        let n = h.state().session().doc().unwrap().measurements.len();
        let pane = h.get_by_label("Image").rect();
        click_at(h, egui::pos2((TOOL_PANE + pane.left() - 12.0) / 2.0, 450.0));
        h.run_steps(2);
        let added = h.state().session().doc().unwrap().measurements.len() > n;
        // Taken back, so leaving the file asks nothing.
        if added {
            h.state_mut().command("measure.remove", &json!({ "index": n })).unwrap();
            h.run_steps(1);
            assert!(!h.state().unsaved());
        }
        added
    };
    h.state_mut().command("ui.wand", &json!({ "on": true })).unwrap();
    h.state_mut().command("file.next", &json!(null)).unwrap();
    settle(&mut h);
    assert!(h.state().session().doc().is_some_and(|d| d.path.ends_with("a.tiff")));
    assert!(wand_adds(&mut h), "the wand is on again: {}", h.state().session().status);
    // → twice while looking: still back.
    h.state_mut().command("file.next", &json!(null)).unwrap();
    h.state_mut().command("file.next", &json!(null)).unwrap();
    settle(&mut h);
    assert!(wand_adds(&mut h), "the wand is on again after two: {}", h.state().session().status);
    // While a search looks, a click adds nothing (to the file still shown); Esc stops the search, and the wand is
    // the tool still (tools stay chosen; a second Esc would go back to Select).
    h.state_mut().command("file.next", &json!(null)).unwrap();
    assert!(!h.state().wand_on(), "waits while the folder is searched");
    h.key_press(Key::Escape);
    h.run_steps(1);
    assert!(h.state().session().searching().is_none(), "Esc stopped the search");
    assert_eq!(h.state().tool(), "wand");
    settle(&mut h);
    assert!(wand_adds(&mut h));
    h.state_mut().command("ui.wand", &json!({ "on": true })).unwrap();
    // Chosen off meanwhile: it stays off.
    h.state_mut().command("file.next", &json!(null)).unwrap();
    h.state_mut().command("ui.wand", &json!({ "on": false })).unwrap();
    settle(&mut h);
    assert!(!wand_adds(&mut h));
}

#[test]
fn the_wand_stays_off_when_the_visible_photo_is_shown_during_a_folder_search() {
    // A thermogram with a photo, and after it in the folder a file that only looks like one.
    let dir = temp_dir("wand-search-visible");
    std::fs::copy(testfile("flir_c2.jpg"), dir.join("a.jpg")).unwrap();
    std::fs::write(dir.join("b.jpg"), b"not a thermogram").unwrap();
    let mut h = harness(Start { file: Some(dir.join("a.jpg")), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("ui.wand", &json!({ "on": true })).unwrap();
    // While the folder is searched (commands one after another, before a frame looks at the search): the photo, then
    // the thermal image again.
    h.state_mut().command("file.next", &json!(null)).unwrap();
    assert!(h.state().session().searching().is_some());
    h.state_mut().command("view.mode", &json!({ "mode": "visible" })).unwrap();
    h.state_mut().command("view.mode", &json!({ "mode": "thermal" })).unwrap();
    settle(&mut h);
    assert!(h.state().session().doc().is_some_and(|d| d.path.ends_with("a.jpg")));
    assert!(!h.state().wand_on(), "the wand stopped by the photo stays off");
}

#[test]
fn the_inspector_sets_an_isotherm_band_and_shows_it_on_the_bar() {
    let dir = temp_dir("isotherm-ui");
    let mut h = harness(Start { file: Some(radiometric(&dir)), prefs: Some(dir.join("prefs.json")), ..Start::default() });
    settle(&mut h);
    h.run_steps(10);
    let iso = |h: &Harness<'_, App>| h.state().session().view().isotherm;
    assert_eq!(iso(&h), None);
    assert!(h.query_by_label("Isotherm from").is_none(), "off: one row, without the band's ends");
    // Switched on: from 60 % to 80 % of the range, green.
    let (lo, hi) = h.state().session().view().range;
    let (lo, hi) = (lo.min(hi), lo.max(hi));
    h.get_by_label("Isotherm").click();
    h.run_steps(3);
    let i = iso(&h).unwrap();
    let near_in = |v: Option<f32>, lo: f32, hi: f32, share: f32| v.is_some_and(|v| (v - (lo + (hi - lo) * share)).abs() < 0.01);
    let near = |v: Option<f32>, share: f32| near_in(v, lo, hi, share);
    assert!(near(i.from, 0.6) && near(i.to, 0.8), "{i:?} in {lo}…{hi}");
    assert_eq!(i.colour, planck_thermogram::palette::Isotherm::COLOUR);
    // To off: all from 60 % up.
    h.get_by_label("Isotherm to").click();
    h.run_steps(3);
    assert!(iso(&h).unwrap().to.is_none() && h.get_by_label("Isotherm to temperature").accesskit_node().is_disabled());
    // On again: back where it was; then typed below from, it stops at from (about a band of one temperature).
    h.get_by_label("Isotherm to").click();
    h.run_steps(3);
    assert_eq!(iso(&h).unwrap().to, i.to, "the end comes back at its temperature");
    h.get_by_label("Isotherm to temperature").click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label("Isotherm to temperature").type_text(&format!("{lo:.1}"));
    h.key_press(Key::Enter);
    h.run_steps(3);
    let i = iso(&h).unwrap();
    // (At the field's one decimal.)
    let (f, t) = (i.from.unwrap(), i.to.unwrap());
    assert!(t >= f && t - f < 0.06, "{i:?}");
    // Both ends off: no isotherm.
    h.get_by_label("Isotherm from").click();
    h.run_steps(3);
    h.get_by_label("Isotherm to").click();
    h.run_steps(3);
    assert_eq!(iso(&h), None);
    // Switched on: as it was last, with only the end that was on last (to, its temperature kept); off and on
    // again, the same, an open end too.
    h.get_by_label("Isotherm").click();
    h.run_steps(3);
    let before = iso(&h).unwrap();
    assert_eq!((before.from, before.to), (None, i.to), "{before:?}");
    h.get_by_label("Isotherm").click();
    h.run_steps(3);
    assert_eq!(iso(&h), None);
    h.get_by_label("Isotherm").click();
    h.run_steps(3);
    assert_eq!(iso(&h), Some(before));
    h.state_mut().command("scale.isotherm", &json!({"from": 1, "to": 2})).unwrap();
    h.run_steps(3);
    h.get_by_label("Isotherm").click();
    h.run_steps(3);
    assert_eq!(iso(&h), None);
    h.get_by_label("Isotherm").click();
    h.run_steps(3);
    assert_eq!(iso(&h).map(|i| (i.from, i.to)), Some((Some(1.0), Some(2.0))));
    // A command sets it as the controls do.
    h.state_mut().command("scale.isotherm", &json!({"from": null, "to": hi, "colour": "#0000ff"})).unwrap();
    h.run_steps(3);
    assert_eq!(iso(&h).map(|i| (i.from, i.to, i.colour)), Some((None, Some(hi), [0, 0, 255])));
    // Another file starts afresh: switched on, 60 % to 80 % of the range it shows then, not the last file's band.
    let next = dir.join("next.png");
    let ck = |c: f32| ((c + 273.15) * 100.0).round() as u16;
    image::ImageBuffer::<image::Luma<u16>, _>::from_fn(8, 4, |x, _| image::Luma([ck(100.0 + 10.0 * x as f32)])).save(&next).unwrap();
    h.state_mut().command("scale.isotherm", &json!({"on": false})).unwrap();
    h.state_mut().command("file.open", &json!({"path": next})).unwrap();
    settle(&mut h);
    h.run_steps(3);
    h.state_mut().command("range.set", &json!({"low": 100, "high": 200})).unwrap();
    h.run_steps(3);
    h.get_by_label("Isotherm").click();
    h.run_steps(3);
    let i = iso(&h).unwrap();
    assert_eq!((i.from, i.to), (Some(160.0), Some(180.0)), "{i:?}");
    // A band saved with an analysis is not brought back after "Back to the file's own" (the file was opened without
    // one): switched on then, it starts afresh from the range shown.
    h.state_mut().command("scale.isotherm", &json!({"from": 101, "to": 102, "colour": "#ff00ff"})).unwrap();
    h.run_steps(3);
    h.state_mut().command("analysis.save", &json!(null)).unwrap();
    h.state_mut().command("analysis.revert", &json!(null)).unwrap();
    h.run_steps(3);
    assert_eq!(iso(&h), None, "the file's own has none");
    let (lo, hi) = h.state().session().view().range;
    let (lo, hi) = (lo.min(hi), lo.max(hi));
    h.get_by_label("Isotherm").click();
    h.run_steps(3);
    let i = iso(&h).unwrap();
    assert!(near_in(i.from, lo, hi, 0.6) && near_in(i.to, lo, hi, 0.8) && i.colour == planck_thermogram::palette::Isotherm::COLOUR, "{i:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_project_is_named_in_the_header_and_its_files_fill_the_strip() {
    let dir = temp_dir("project-ui");
    let images = dir.join("images");
    std::fs::create_dir_all(&images).unwrap();
    let (a, b) = (images.join("a.png"), images.join("b.png"));
    png16(&a, 20.0);
    png16(&b, 30.0);
    // A file of the folder the project leaves out.
    png16(&images.join("c.png"), 40.0);
    let mut h = harness(Start { file: Some(a.clone()), prefs: Some(dir.join("prefs.json")), ..Start::default() });
    settle(&mut h);
    assert!(h.query_by_label_contains("survey ›").is_none());
    let project = dir.join("survey.planck-project.json");
    h.state_mut().command("project.new", &json!({"path": project, "files": [a, b]})).unwrap();
    h.run_steps(3);
    assert_eq!(h.state().session().folder().len(), 2, "the project's files, not the folder's three");
    h.get_by_label("survey ›");
    h.get_by_label("1 / 2");
    // Changes, then the project opened again: the viewer asks first, and Don't save keeps the project as saved.
    h.state_mut().command("measure.add", &json!({"items": [{"shape": [1, 1], "name": "Spot"}]})).unwrap();
    h.run_steps(2);
    h.state_mut().command("project.open", &json!({"path": project})).unwrap();
    h.run_steps(2);
    h.get_by_label("Don't save").click();
    settle(&mut h);
    assert!(h.state().session().doc().unwrap().measurements.is_empty());
    h.state_mut().command("project.close", &json!({})).unwrap();
    h.run_steps(3);
    assert!(h.query_by_label_contains("survey ›").is_none());
    assert_eq!(h.state().session().folder().len(), 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_measurements_own_parameters_are_ticked_and_typed_in_the_parameters_card() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    // The measurements in view.
    h.state_mut().command("ui.card", &json!({ "card": "image", "on": false })).unwrap();
    h.state_mut().command("measure.add", &json!({ "items": [{ "shape": [10, 35, 25, 15], "name": "Pipe" }] })).unwrap();
    h.get_by_role_and_label(Role::Tab, "Measure").click();
    h.run_steps(2);
    // Nothing selected: nothing to give its own.
    assert!(h.query_by_label_contains("Select a measurement to give it local parameters").is_some());
    h.get_by_label("Pipe").click();
    h.run_steps(2);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().selected(), Some(0));
    h.get_by_role_and_label(Role::Button, "Parameters").click();
    h.run_steps(6);
    // One line while it has none: opened, its values.
    assert!(h.query_by_label("Give Pipe a local emissivity").is_none(), "closed while unused");
    h.get_by_label("Local parameters for Pipe").click();
    h.run_steps(3);
    let image = h.state().session().readings()[0].0.unwrap();
    // Ticked: its own, the image's value to start with, so nothing is read otherwise yet.
    h.get_by_label("Give Pipe a local emissivity").click();
    h.run_steps(3);
    let own = h.state().session().doc().unwrap().measurements[0].parameters.unwrap();
    let file_e = h.state().session().doc().unwrap().t.metadata.radiometry.unwrap().emissivity;
    assert_eq!(own.emissivity, Some(file_e));
    assert_eq!(own.reflected_c, None);
    assert_eq!(h.state().session().readings()[0].0.unwrap().mean.to_bits(), image.mean.to_bits());
    // Typed: read with it.
    h.get_by_label("Local emissivity of Pipe").click();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label("Local emissivity of Pipe").type_text("0.3");
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(h.state().session().doc().unwrap().measurements[0].parameters.unwrap().emissivity, Some(0.3));
    assert!(h.state().session().readings()[0].0.unwrap().mean > image.mean, "a lower emissivity, a warmer reading");
    // Unticked: the image's again (and the line stays open while in use).
    h.get_by_label("Give Pipe a local emissivity").click();
    h.run_steps(3);
    assert!(h.state().session().doc().unwrap().measurements[0].parameters.is_none());
    // Given some by a command: open by itself.
    h.state_mut().command("ui.card", &json!({ "card": "image", "on": false })).unwrap();
    h.state_mut().command("measure.add", &json!({ "items": [{ "shape": [40, 20, 10, 10], "name": "Duct" }] })).unwrap();
    h.state_mut().command("measure.setParameters", &json!({ "name": "Duct", "emissivity": 0.4 })).unwrap();
    h.run_steps(2);
    h.get_by_label("Duct").scroll_to_me();
    h.run_steps(4);
    h.get_by_label("Duct").click();
    h.run_steps(2);
    h.key_press(Key::Escape);
    h.run_steps(4);
    assert!(h.query_by_label("Give Duct a local emissivity").is_some(), "open where it has some");
    // Its last one unticked: the image's again, and the section stays open under the hand.
    h.get_by_label("Give Duct a local emissivity").scroll_to_me();
    h.run_steps(4);
    h.get_by_label("Give Duct a local emissivity").click();
    h.run_steps(3);
    let ms = &h.state().session().doc().unwrap().measurements;
    assert!(ms[1].parameters.is_none(), "{:?} {}", ms[1], h.state().session().status);
    assert!(h.query_by_label("Give Duct a local emissivity").is_some(), "still open");
    assert_eq!(h.state().session().readings()[0].0.unwrap().mean.to_bits(), image.mean.to_bits());
}

/// A local parameter typed into the selected measurement, then one above it removed with that click: the typed value
/// goes to the measurement it was typed for.
#[test]
fn a_local_parameter_typed_before_a_removal_above_goes_where_it_was_typed() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("ui.card", &json!({ "card": "image", "on": false })).unwrap();
    h.state_mut()
        .command("measure.add", &json!({ "items": [{ "shape": [10, 35, 25, 15], "name": "Pipe" }, { "shape": [40, 20, 10, 10], "name": "Duct", "parameters": { "emissivity": 0.4 } }] }))
        .unwrap();
    h.get_by_role_and_label(Role::Tab, "Measure").click();
    h.run_steps(2);
    h.get_by_label("Duct").click();
    h.run_steps(2);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().selected(), Some(1));
    h.get_by_role_and_label(Role::Button, "Parameters").click();
    h.run_steps(6);
    h.get_by_label("Local emissivity of Duct").scroll_to_me();
    h.run_steps(3);
    h.get_by_label("Local emissivity of Duct").click();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label("Local emissivity of Duct").type_text("0.3");
    h.run_steps(1);
    h.get_by_label("Remove Pipe").scroll_to_me();
    h.run_steps(3);
    h.get_by_label("Remove Pipe").click();
    h.run_steps(4);
    let ms = &h.state().session().doc().unwrap().measurements;
    assert_eq!(ms.len(), 1, "{}", h.state().session().status);
    assert_eq!(ms[0].display_label(), "Duct");
    assert_eq!(ms[0].parameters.unwrap().emissivity, Some(0.3), "{}", h.state().session().status);
}

#[test]
fn the_uncertainty_tools_are_off_until_turned_on_or_asked_for() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    assert!(!h.state().uncertainty_shown(), "off by default");
    h.state_mut().command("ui.uncertainty", &json!({ "on": true })).unwrap();
    assert!(h.state().uncertainty_shown());
    h.state_mut().command("ui.uncertainty", &json!({ "on": false })).unwrap();
    assert!(!h.state().uncertainty_shown());
    // Asked for: shown, and kept on.
    h.state_mut().command("ui.uncertainties", &json!(null)).unwrap();
    h.run_steps(2);
    assert!(h.state().uncertainty_shown());
    assert!(h.query_by_label("Uncertainty of the emissivity").is_some(), "the ± column");
    // Off again, but uncertainties given: still shown, so they can be changed or cleared, and asking for them
    // leaves the setting off.
    h.state_mut().command("ui.uncertainty", &json!({ "on": false })).unwrap();
    h.state_mut().command("params.uncertainty", &json!({ "emissivity": 0.02 })).unwrap();
    assert!(h.state().uncertainty_shown());
    h.state_mut().command("ui.uncertainties", &json!(null)).unwrap();
    h.state_mut().command("params.uncertaintyClear", &json!(null)).unwrap();
    assert!(!h.state().uncertainty_shown());
}

#[test]
fn a_new_alarm_starts_above_the_pictures_hottest_with_local_parameters() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    // A low local emissivity: the pipe reads hotter than anything in the image read with the file's.
    h.state_mut()
        .command("measure.add", &json!({ "items": [{ "shape": [10, 35, 25, 15], "name": "Pipe", "parameters": { "emissivity": 0.3 } }] }))
        .unwrap();
    h.run_steps(2);
    let image_max = h.state().session().doc().unwrap().stats.unwrap().max;
    let picture_max = h.state().session().picture_stats().unwrap().max;
    assert!(picture_max > image_max.ceil() + 1.0, "the premise: the picture is hotter");
    h.state_mut().command("ui.card", &json!({ "card": "image", "on": false })).unwrap();
    h.run_steps(2);
    h.get_by_label("+ Alarm").click();
    h.run_steps(2);
    let alarms = h.state().session().alarms();
    assert_eq!(alarms[0].0.limit, f64::from(picture_max).ceil() + 1.0);
    assert_eq!(alarms[0].1[0], Some(planck_thermogram::threshold::Verdict::Clear), "the pipe starts clear");
}

#[test]
fn a_selected_measurement_is_made_a_mask_region_and_its_emissivity_typed() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("ui.card", &json!({ "card": "image", "on": false })).unwrap();
    h.state_mut().command("ui.card", &json!({ "card": "histogram", "on": false })).unwrap();
    h.state_mut()
        .command("measure.add", &json!({ "items": [{ "shape": [10, 35, 25, 15], "name": "Pipe" }, { "shape": [50, 5, 8, 8], "name": "Wall" }] }))
        .unwrap();
    h.get_by_role_and_label(Role::Tab, "Measure").click();
    h.run_steps(2);
    h.get_by_label("Pipe").click();
    h.run_steps(2);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().selected(), Some(0));
    // The mask's section in view.
    h.state_mut().command("ui.card", &json!({ "card": "measurements", "on": false })).unwrap();
    h.run_steps(2);
    let file_e = h.state().session().doc().unwrap().t.metadata.radiometry.unwrap().emissivity;
    // Closed while the mask is empty: opened, the selected box offered.
    h.get_by_label("Emissivity mask").click();
    h.run_steps(3);
    h.get_by_label("Make Pipe a mask region").click();
    h.run_steps(3);
    let doc = h.state().session().doc().unwrap();
    assert_eq!(doc.measurements.len(), 1, "the measurement became the region: {}", h.state().session().status);
    assert_eq!(h.state().selected(), None, "nothing selected, not Wall in its place");
    assert_eq!((doc.mask[0].label.as_str(), doc.mask[0].parameters.unwrap().emissivity), ("Pipe", Some(file_e)));
    // Typed: the picture under it read with it.
    let before = h.state().session().temperature_at(20, 40).unwrap();
    let field = "Emissivity of the mask's Pipe";
    h.get_by_label(field).click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label(field).type_text("0.3");
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(h.state().session().doc().unwrap().mask[0].parameters.unwrap().emissivity, Some(0.3));
    assert!(h.state().session().temperature_at(20, 40).unwrap() > before + 1.0);
    // Removed: the image again.
    h.get_by_label("Remove Pipe from the mask").click();
    h.run_steps(3);
    assert!(h.state().session().doc().unwrap().mask.is_empty());
    assert_eq!(h.state().session().temperature_at(20, 40), Some(before));
}

#[test]
fn an_imported_emissivity_image_is_shown_in_the_mask_section_and_removed_there() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    for card in ["image", "histogram", "measurements"] {
        h.state_mut().command("ui.card", &json!({ "card": card, "on": false })).unwrap();
    }
    let (w, ht) = {
        let t = &h.state().session().doc().unwrap().t;
        (t.width(), t.height())
    };
    let dir = temp_dir("emissivity");
    let path = dir.join("walls.csv");
    let rows: Vec<String> = (0..ht).map(|y| vec![if y < 10 { "0.5" } else { "0" }; w].join(";")).collect();
    std::fs::write(&path, rows.join("\n")).unwrap();
    let before = h.state().session().temperature_at(3, 3).unwrap();
    h.state_mut().command("mask.importEmissivity", &json!({ "path": path })).unwrap();
    h.run_steps(3);
    assert!(h.state().session().temperature_at(3, 3).unwrap() > before + 1.0, "read with 0.5 there");
    // Open as an image is added, naming it.
    h.get_by_label("Emissivity mask (image)");
    h.get_by_label("Image walls.csv");
    h.get_by_label("Remove the emissivity image").click();
    h.run_steps(3);
    assert!(h.state().session().doc().unwrap().emissivity.is_none());
    assert_eq!(h.state().session().temperature_at(3, 3), Some(before));
    // Closed again with nothing in it; opened, the import offered in its place.
    h.get_by_label("Emissivity mask").click();
    h.run_steps(3);
    h.get_by_label("Import emissivity image…");
}

#[test]
fn in_a_browser_an_emissivity_image_comes_from_the_page_s_picker() {
    let mut h = harness(Start { browser: true, ..Start::default() });
    h.state_mut().open_files(vec![("flir_c2.jpg".to_owned(), std::fs::read(testfile("flir_c2.jpg")).unwrap())]);
    settle(&mut h);
    for card in ["image", "histogram", "measurements"] {
        h.state_mut().command("ui.card", &json!({ "card": card, "on": false })).unwrap();
    }
    h.run_steps(2);
    h.get_by_label("Emissivity mask").click();
    h.run_steps(3);
    // The same control as on the desktop: it asks the page for its picker, nothing imported by itself.
    h.get_by_label("Import emissivity image…").click();
    h.run_steps(2);
    assert!(h.state_mut().take_emissivity_request());
    assert!(!h.state_mut().take_emissivity_request(), "asked once");
    let (w, ht) = {
        let t = &h.state().session().doc().unwrap().t;
        (t.width(), t.height())
    };
    let rows: Vec<String> = (0..ht).map(|_| vec!["0.5"; w].join(";")).collect();
    h.state_mut().import_emissivity("walls.csv", rows.join("\n").as_bytes());
    h.run_steps(3);
    assert_eq!(h.state().session().doc().unwrap().emissivity.as_ref().map(|e| e.name.as_str()), Some("walls.csv"));
    // Read after another file opened: not imported into that one.
    h.state_mut().command("mask.removeEmissivity", &json!(null)).unwrap();
    h.run_steps(3);
    h.get_by_label("Import emissivity image…").click();
    h.run_steps(2);
    assert!(h.state_mut().take_emissivity_request());
    h.state_mut().open_files(vec![("again.jpg".to_owned(), std::fs::read(testfile("flir_c2.jpg")).unwrap())]);
    settle(&mut h);
    h.state_mut().import_emissivity("late.csv", rows.join("\n").as_bytes());
    assert!(h.state().session().status.contains("picked before another file or analysis"), "{}", h.state().session().status);
    assert!(h.state().session().doc().unwrap().emissivity.is_none());
    // Read after a saved analysis was given for the file shown: the analysis's image stays.
    let pick = |h: &mut Harness<'_, App>| {
        h.get_by_label("Import emissivity image…").click();
        h.run_steps(2);
        assert!(h.state_mut().take_emissivity_request());
    };
    pick(&mut h);
    h.state_mut().import_emissivity("saved.csv", rows.join("\n").as_bytes());
    let text = h.state().session().analysis_text().unwrap();
    h.state_mut().command("mask.removeEmissivity", &json!(null)).unwrap();
    h.run_steps(3);
    pick(&mut h);
    h.state_mut().open_files(vec![("again.jpg.planck.json".to_owned(), text.into_bytes())]);
    settle(&mut h);
    assert_eq!(h.state().session().doc().unwrap().emissivity.as_ref().map(|e| e.name.as_str()), Some("saved.csv"), "{}", h.state().session().status);
    h.state_mut().import_emissivity("late.csv", rows.join("\n").as_bytes());
    assert!(h.state().session().status.contains("picked before another file or analysis"), "{}", h.state().session().status);
    assert_eq!(h.state().session().doc().unwrap().emissivity.as_ref().map(|e| e.name.as_str()), Some("saved.csv"));
    // Read after the file's own analysis was gone back to: the one reverted to stays without one.
    h.state_mut().command("mask.removeEmissivity", &json!(null)).unwrap();
    h.run_steps(3);
    pick(&mut h);
    h.state_mut().command("analysis.revert", &json!(null)).unwrap();
    settle(&mut h);
    h.get_by_role_and_label(Role::Button, "Don't save").click();
    settle(&mut h);
    assert!(h.state().session().status.starts_with("Back to the file's own"), "{}", h.state().session().status);
    let before = h.state().session().doc().unwrap().emissivity.as_ref().map(|e| e.name.clone());
    h.state_mut().import_emissivity("late.csv", rows.join("\n").as_bytes());
    assert!(h.state().session().status.contains("picked before another file or analysis"), "{}", h.state().session().status);
    assert_eq!(h.state().session().doc().unwrap().emissivity.as_ref().map(|e| e.name.clone()), before);
    // A file of another size: said so, nothing changed. (The changes made here are let go.)
    h.state_mut().open_files(vec![("flir_c2.jpg".to_owned(), std::fs::read(testfile("flir_c2.jpg")).unwrap())]);
    settle(&mut h);
    h.get_by_role_and_label(Role::Button, "Don't save").click();
    settle(&mut h);
    h.get_by_label("Import emissivity image…").click();
    h.run_steps(2);
    assert!(h.state_mut().take_emissivity_request());
    h.state_mut().import_emissivity("small.csv", b"0.5;0.5\n0.5;0.5");
    assert!(h.state().session().status.contains("2×2 pixels"), "{}", h.state().session().status);
    assert!(h.state().session().doc().unwrap().emissivity.is_none());
}

#[test]
fn the_report_window_moves_adds_and_removes_blocks_and_keeps_a_default_page() {
    let dir = temp_dir("report-window");
    let prefs = dir.join("prefs.json");
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), prefs: Some(prefs.clone()), ..Start::default() });
    // Tall enough for the inspector's report cards and the image's below them.
    h.set_size(egui::vec2(1200.0, 2000.0));
    settle(&mut h);
    h.get_by_role_and_label(Role::Tab, "View").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Report").click();
    h.run_steps(4);
    let page = h.get_by_label("Report page").rect();
    let layout = || h.state().session().report_layout().unwrap();
    let before = layout();
    let (pw, _) = before.size_mm();
    let scale = page.width() / pw;
    // The title block (the built-in page's first), dragged 10 mm left and 10 mm down.
    let [x, y, w, h0] = before.blocks[0].at;
    let from = page.min + egui::vec2(x + w / 2.0, y + h0 / 2.0) * scale;
    drag(&mut h, from, from + egui::vec2(-10.0, 10.0) * scale);
    let moved = h.state().session().report_layout().unwrap();
    let [x2, y2, _, _] = moved.blocks[0].at;
    assert!((x2 - x + 10.0).abs() < 1.0 && (y2 - y - 10.0).abs() < 1.0, "{:?} → {:?}", before.blocks[0].at, moved.blocks[0].at);
    assert_eq!(h.state().session().doc().unwrap().report.as_ref(), Some(&moved));
    // Chosen, it can be removed.
    h.get_by_role_and_label(Role::Button, "Remove").click();
    h.run_steps(2);
    assert_eq!(h.state().session().report_layout().unwrap().blocks.len(), before.blocks.len() - 1, "{}", h.state().session().status);
    // Added from the list.
    h.get_by_label("Add a block").click();
    h.run_steps(2);
    // (The list scrolls where the window is short: to its end, where Text is.)
    let over = h.get_by_label("Text").rect().center() - egui::vec2(0.0, 60.0);
    for _ in 0..4 {
        h.event(egui::Event::PointerMoved(over));
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(2);
    }
    h.get_by_label("Text").click();
    h.run_steps(2);
    let added = h.state().session().report_layout().unwrap();
    assert_eq!(added.blocks.len(), before.blocks.len(), "{}", h.state().session().status);
    assert_eq!(added.blocks.last().unwrap().kind, planck_engine::report::Kind::Text);
    // A click on the page's margin, where no block is, chooses none (and its controls go).
    let page = h.get_by_label("Report page").rect();
    let margin = page.max - egui::vec2(3.0, 3.0) * scale;
    h.hover_at(margin);
    h.run_steps(1);
    h.drag_at(margin);
    h.run_steps(1);
    h.drop_at(margin);
    h.run_steps(2);
    assert!(h.query_by_label("To front").is_none());
    // Made the default: kept in the settings; the file keeps its own layout (its analysis draws the same page
    // anywhere).
    h.get_by_role_and_label(Role::Button, "Make default").click();
    h.run_steps(2);
    assert_eq!(h.state().session().doc().unwrap().report.as_ref(), Some(&added), "{}", h.state().session().status);
    let kept = planck_engine::Prefs::load(&prefs).report_template.flatten().expect("a default page kept");
    assert_eq!(kept, added);
    // A new window starts with it.
    let h2 = harness(Start { file: Some(testfile("flir_c2.jpg")), prefs: Some(prefs.clone()), ..Start::default() });
    assert_eq!(h2.state().session().default_report(), added);
    // Back to the built-in one.
    h.get_by_role_and_label(Role::Button, "Built-in default").click();
    h.run_steps(2);
    assert_eq!(planck_engine::Prefs::load(&prefs).report_template, Some(None));
    // Esc lets the chosen block go; the tab stays.
    // (Chosen on the page: the title, the built-in page's first block.)
    let page = h.get_by_label("Report page").rect();
    let [x, y, w, h0] = h.state().session().report_layout().unwrap().blocks[0].at;
    click_at(&mut h, page.min + egui::vec2(x + w / 2.0, y + h0 / 2.0) * (page.width() / pw));
    h.run_steps(2);
    assert!(h.query_by_label("To front").is_some());
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(h.query_by_label("To front").is_none());
    assert!(h.query_by_label("Report page").is_some());
    // The thermal image's tab shows the picture again.
    h.get_by_role_and_label(Role::Tab, "Thermal image").click();
    h.run_steps(2);
    assert!(h.query_by_label("Report page").is_none());
}

#[test]
fn the_report_is_a_tab_beside_the_thermal_image_laid_out_in_the_inspector_and_moved_by_the_keys() {
    // No file: no tabs.
    let mut h = harness(Start::default());
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::Tab, "Report").is_none());
    // A folder of two thermograms, so the arrows have somewhere to go.
    let dir = temp_dir("report-tab");
    std::fs::copy(testfile("flir_c2.jpg"), dir.join("a.jpg")).unwrap();
    std::fs::copy(testfile("flir_c2.jpg"), dir.join("b.jpg")).unwrap();
    let mut h = harness(Start { file: Some(dir.join("a.jpg")), ..Start::default() });
    h.set_size(egui::vec2(1200.0, 2000.0));
    settle(&mut h);
    let shown = |h: &Harness<'_, App>| h.state().session().doc().unwrap().path.file_name().unwrap().to_owned();
    assert!(h.query_by_label("Report page").is_none());
    assert!(h.query_by_label("Blocks").is_none(), "the report's cards only on its tab");
    // The thermal image's tab alone until the report is opened.
    assert!(h.query_by_role_and_label(Role::Tab, "Thermal image").is_some());
    assert!(h.query_by_role_and_label(Role::Tab, "Report").is_none());
    // The inspector hidden and a line begun: opening the report stops the line (its keys are the page's now) and
    // shows the inspector (its settings are there).
    h.state_mut().command("ui.inspector", &json!({ "on": false })).unwrap();
    h.state_mut().command("ui.drawLine", &serde_json::Value::Null).unwrap();
    h.run_steps(2);
    // Opened: its tab, the page, and the report's cards in the inspector, the image's below them.
    h.get_by_role_and_label(Role::Tab, "View").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Report").click();
    h.run_steps(4);
    let measurements = |h: &Harness<'_, App>| h.state().session().doc().unwrap().measurements.len();
    let before = measurements(&h);
    h.get_by_role_and_label(Role::Tab, "Thermal image").click();
    h.run_steps(2);
    let canvas = h.get_by_role_and_label(Role::Tab, "Thermal image").rect().left_bottom() + egui::vec2(200.0, 200.0);
    for p in [canvas, canvas + egui::vec2(80.0, 40.0)] {
        click_at(&mut h, p);
        h.run_steps(2);
    }
    assert_eq!(measurements(&h), before, "no line drawn: it was stopped");
    h.get_by_role_and_label(Role::Tab, "Report").click();
    h.run_steps(4);
    assert!(h.query_by_label("Report page").is_some());
    for card in ["Report", "Blocks", "Layout", "Notes on the report", "Image"] {
        assert!(h.query_all_by_label(card).count() > 0, "the {card} card");
    }
    // A block chosen on the page: its card; the arrows move it (not to the folder's next file), Shift by 10 mm.
    let page = h.get_by_label("Report page").rect();
    let layout = |h: &Harness<'_, App>| h.state().session().report_layout().unwrap();
    let (pw, _) = layout(&h).size_mm();
    let [x, y, w, h0] = layout(&h).blocks[0].at;
    click_at(&mut h, page.min + egui::vec2(x + w / 2.0, y + h0 / 2.0) * (page.width() / pw));
    h.run_steps(2);
    assert!(h.query_by_label("Title block").is_some(), "{:?}", h.state().session().status);
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::SHIFT, Key::ArrowDown);
    h.run_steps(2);
    let [x2, y2, _, _] = layout(&h).blocks[0].at;
    assert!((x2 - x - 1.0).abs() < 0.01 && (y2 - y - 10.0).abs() < 0.01, "{:?} → {:?}", [x, y], [x2, y2]);
    assert_eq!(shown(&h), "a.jpg");
    // Asked to save before leaving the file (PageDown, with the change not saved): the question has the keys.
    let count = layout(&h).blocks.len();
    h.key_press(Key::PageDown);
    h.run_steps(2);
    h.key_press(Key::Delete);
    h.run_steps(2);
    assert_eq!(layout(&h).blocks.len(), count, "nothing removed under the question");
    // Esc closes the question, as Cancel, and only it: the block stays chosen.
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::Button, "Cancel").is_none(), "the question closed");
    assert!(h.query_by_label("To front").is_some(), "the block still chosen");
    // A script reordering the blocks: the number chosen would name another, so the choice goes.
    let mut reordered = layout(&h);
    reordered.blocks.reverse();
    h.state_mut().command("report.set", &json!({ "layout": reordered.to_json() })).unwrap();
    h.run_steps(2);
    assert!(h.query_by_label("To front").is_none(), "no block chosen after the script");
    h.state_mut().command("report.set", &json!({ "layout": serde_json::Value::Null })).unwrap();
    h.run_steps(2);
    let [x, y, w, h0] = layout(&h).blocks[0].at;
    click_at(&mut h, page.min + egui::vec2(x + w / 2.0, y + h0 / 2.0) * (page.width() / pw));
    h.run_steps(2);
    // Delete removes it; with none chosen, the arrows go through the folder again.
    let count = layout(&h).blocks.len();
    h.key_press(Key::Delete);
    h.run_steps(2);
    assert_eq!(layout(&h).blocks.len(), count - 1);
    // (Saved first: with changes not saved, the viewer would ask before leaving the file.)
    h.state_mut().command("analysis.save", &serde_json::Value::Null).unwrap();
    h.key_press(Key::ArrowRight);
    settle(&mut h);
    assert_eq!(shown(&h), "b.jpg");
    // A measuring tool draws on the thermal image: its tab comes back, the report's stays.
    h.state_mut().command("ui.report", &json!({ "on": true })).unwrap();
    h.run_steps(2);
    h.state_mut().command("ui.drawLine", &serde_json::Value::Null).unwrap();
    h.run_steps(2);
    assert!(h.query_by_label("Report page").is_none());
    assert!(h.query_by_label("Blocks").is_none());
    h.key_press(Key::Escape);
    h.run_steps(2);
    // Its tab again, then closed by its ×: the thermal image's tab alone.
    h.get_by_role_and_label(Role::Tab, "Report").click();
    h.run_steps(2);
    assert!(h.query_by_label("Report page").is_some());
    h.get_by_role_and_label(Role::Button, "Close the report").click();
    h.run_steps(2);
    assert!(h.query_by_label("Report page").is_none());
    assert!(h.query_by_role_and_label(Role::Tab, "Report").is_none());
    assert!(h.query_by_role_and_label(Role::Tab, "Thermal image").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_report_windows_typing_is_set_at_once_and_never_written_back_over_an_analysis() {
    let dir = temp_dir("report-typing");
    let file = dir.join("t.jpg");
    std::fs::copy(testfile("flir_c2.jpg"), &file).unwrap();
    // An analysis elsewhere with notes of its own.
    let other = dir.join("other.planck.json");
    {
        let mut s = planck_engine::Session::default();
        s.open(&file, true).unwrap();
        s.run("notes.set", &json!({ "text": "Roof leak" })).unwrap();
        s.save_analysis(Some(&other), false).unwrap();
    }
    let mut h = harness(Start { file: Some(file.clone()), ..Start::default() });
    // Tall enough for the inspector's report cards and the image's below them.
    h.set_size(egui::vec2(1200.0, 2000.0));
    settle(&mut h);
    h.state_mut().command("ui.report", &json!({ "on": true })).unwrap();
    h.run_steps(4);
    // Notes typed are set as typed.
    h.get_by_label("Report notes").click();
    h.run_steps(1);
    h.get_by_label("Report notes").type_text("Damp corner");
    h.run_steps(2);
    assert_eq!(h.state().session().notes(), Some("Damp corner"));
    // An analysis applied: its notes stay, however the window is used or closed after.
    // (Saved first: with changes not saved, the viewer would ask before applying another.)
    h.state_mut().command("analysis.save", &serde_json::Value::Null).unwrap();
    h.state_mut().command("analysis.apply", &json!({ "path": other })).unwrap();
    h.run_steps(2);
    assert_eq!(h.state().session().notes(), Some("Roof leak"));
    let page = h.get_by_label("Report page").rect();
    let corner = page.max - egui::vec2(4.0, 4.0);
    h.hover_at(corner);
    h.run_steps(1);
    h.drag_at(corner);
    h.run_steps(1);
    h.drop_at(corner);
    h.run_steps(2);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().session().notes(), Some("Roof leak"));
    // A title typed, then To front: the title stays.
    h.state_mut().command("ui.report", &json!({ "on": true })).unwrap();
    h.run_steps(4);
    // Chosen on the page (the built-in page's first block): its card comes into view.
    let page = h.get_by_label("Report page").rect();
    let [x, y, w, h0] = h.state().session().report_layout().unwrap().blocks[0].at;
    let pw = h.state().session().report_layout().unwrap().size_mm().0;
    click_at(&mut h, page.min + egui::vec2(x + w / 2.0, y + h0 / 2.0) * (page.width() / pw));
    h.run_steps(3);
    h.get_by_label("Title text").click();
    h.run_steps(1);
    h.get_by_label("Title text").type_text("Survey");
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "To front").click();
    h.run_steps(2);
    let l = h.state().session().report_layout().unwrap();
    assert_eq!(l.blocks.last().unwrap().text.as_deref(), Some("Survey"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_report_window_shrinks_the_page_to_its_blocks_and_takes_any_paper() {
    use planck_engine::report::Paper;
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    let only = json!({ "blocks": [
        { "kind": "thermal", "at": [40, 50, 80, 60] },
        { "kind": "colourBar", "at": [40, 112, 80, 12] },
    ] });
    h.state_mut().command("report.set", &json!({ "layout": only })).unwrap();
    h.state_mut().command("ui.report", &json!({ "on": true })).unwrap();
    h.run_steps(4);
    // Fitted: a page of just the image and its bar, 5 mm around them.
    h.get_by_role_and_label(Role::Button, "Fit to blocks").click();
    h.run_steps(2);
    let l = h.state().session().report_layout().unwrap();
    assert_eq!((l.paper, l.size_mm()), (Paper::Custom { width: 90.0, height: 84.0 }, (90.0, 84.0)), "{}", h.state().session().status);
    // Its size shown, to be changed.
    h.get_by_label("Paper width");
    h.get_by_label("Paper height");
    // Back to A4 from the paper's list: the blocks scaled with it.
    h.get_by_role_and_label(Role::ComboBox, "Paper").click();
    h.run_steps(2);
    h.get_by_label("A4").click();
    h.run_steps(2);
    let l = h.state().session().report_layout().unwrap();
    assert_eq!((l.paper, l.blocks.len()), (Paper::A4, 2));
    assert!(h.query_by_label("Paper width").is_none());
    // The resolution and text sizes are there; the saved page's size follows the dpi.
    h.get_by_label("Resolution");
    h.get_by_label("Page text size");
    h.state_mut().command("report.dpi", &json!({ "dpi": 150 })).unwrap();
    h.run_steps(2);
    assert_eq!(h.state().session().report_layout().unwrap().pixels(), (1240.0, 1754.0));
}

#[test]
fn the_report_windows_measurement_choices_suit_the_block_and_tell_same_names_apart() {
    use planck_engine::report::Target;
    // Two camera spots named alike (a camera may give them), and a line.
    let dir = temp_dir("report-choices");
    let mut b = fixture::Builder::pattern_with_photo(40, 30, 2.0, (0.0, 0.0));
    b.tools = vec![
        fixture::Tool { shown: true, kind: 1, params: vec![5, 6], label: "1".into() },
        fixture::Tool { shown: true, kind: 1, params: vec![20, 15], label: "1".into() },
    ];
    let path = dir.join("c.jpg");
    std::fs::write(&path, b.jpeg()).unwrap();
    let mut h = harness(Start { file: Some(path), ..Start::default() });
    // Tall enough for the inspector's report cards and the image's below them.
    h.set_size(egui::vec2(1200.0, 2000.0));
    settle(&mut h);
    let added = h.state_mut().command("measure.add", &json!({ "items": [{ "shape": "2,25;35,25", "name": "Edge" }] }));
    let blocks = json!([{ "kind": "profile", "at": [10, 10, 90, 60] }, { "kind": "histogram", "at": [10, 80, 90, 60] }]);
    h.state_mut().command("report.set", &json!({ "layout": { "blocks": blocks } })).unwrap();
    h.state_mut().command("ui.report", &json!({ "on": true })).unwrap();
    h.run_steps(4);
    let names = h.state().session().doc().unwrap().measurements.iter().map(|m| m.display_label()).collect::<Vec<_>>();
    assert_eq!(names, ["Sp1", "Sp1", "Edge"], "{added:?}");
    // The profile: lines only.
    h.get_by_label("Profile").click();
    h.run_steps(2);
    h.get_by_label("The profile's measurement").click();
    h.run_steps(2);
    assert!(h.query_by_label("Sp1 (#1)").is_none() && h.query_by_label("Sp1 (#2)").is_none(), "spots are no profile");
    // (The popup's item, a button; the inspector's list below names it too.)
    h.get_by_role_and_label(Role::Button, "Edge").click();
    h.run_steps(2);
    assert_eq!(h.state().session().report_layout().unwrap().blocks[0].measurement, Some(Target::Name("Edge".to_owned())));
    // The histogram: every measurement; the two named alike told apart, kept by place.
    // Chosen on the page (the inspector has a Histogram card too): its middle, 50 × 110 mm on A4.
    let page = h.get_by_label("Report page").rect();
    let at = page.min + egui::vec2(50.0, 110.0) * (page.width() / 210.0);
    h.hover_at(at);
    h.run_steps(1);
    click_at(&mut h, at);
    h.run_steps(2);
    h.get_by_label("The histogram's measurement").click();
    h.run_steps(2);
    h.get_by_label("Sp1 (#2)").click();
    h.run_steps(2);
    assert_eq!(h.state().session().report_layout().unwrap().blocks[1].measurement, Some(Target::Index(1)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_reports_format_choice_closes_when_another_analysis_is_applied() {
    let dir = temp_dir("report-choice");
    let file = dir.join("t.jpg");
    std::fs::copy(testfile("flir_c2.jpg"), &file).unwrap();
    let other = dir.join("other.planck.json");
    {
        let mut s = planck_engine::Session::default();
        s.open(&file, true).unwrap();
        s.run("notes.set", &json!({ "text": "Another" })).unwrap();
        s.save_analysis(Some(&other), false).unwrap();
    }
    let mut h = harness(Start { file: Some(file.clone()), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("ui.report", &json!({ "on": true })).unwrap();
    h.run_steps(4);
    h.get_by_label("Save report…").click();
    h.run_steps(4);
    assert!(h.query_by_label("Save the report").is_some(), "the format is asked");
    // A picture or a PDF.
    for format in ["PNG image", "JPEG image", "PDF document"] {
        assert!(h.query_by_label(format).is_some(), "{format} offered");
    }
    for (format, on) in [("PDF document", true), ("PNG image", false), ("JPEG image", false)] {
        let toggled = h.get_by_role_and_label(Role::RadioButton, format).accesskit_node().toggled();
        assert_eq!(toggled, Some(on.into()), "{format} preselected: {on}");
    }
    // Applied on the same file meanwhile: the choice was for the analysis before, so it goes.
    h.state_mut().command("analysis.apply", &json!({ "path": other })).unwrap();
    h.run_steps(2);
    assert_eq!(h.state().session().notes(), Some("Another"));
    assert!(h.query_by_label("Save the report").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_climate_card_gives_the_dew_point_and_the_surface_humidity_map_downloads() {
    let mut h = harness(Start { browser: true, ..Start::default() });
    h.state_mut().open_files(vec![("wall.jpg".to_owned(), std::fs::read(testfile("flir_c2.jpg")).unwrap())]);
    settle(&mut h);
    for card in ["image", "histogram", "measurements", "parameters"] {
        h.state_mut().command("ui.card", &json!({ "card": card, "on": false })).unwrap();
    }
    h.run_steps(2);
    // Closed without a climate, and nothing to export.
    assert!(h.query_by_label("Inside air temperature").is_none());
    h.get_by_role_and_label(Role::Tab, "Export").click();
    h.run_steps(2);
    assert!(h.query_by_label("Surface\nhumidity…").is_none());
    // Opened: it asks for the inside air.
    h.get_by_label("Climate").click();
    h.run_steps(2);
    // Typed into a field with none given: the first character gives one, and the field keeps its focus for the rest.
    h.get_by_label("Inside air temperature").click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label("Inside air temperature").type_text("2");
    h.run_steps(2);
    h.get_by_label("Inside air temperature").type_text("5");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(h.state().session().climate().map(|c| c.air_c), Some(25.0), "{}", h.state().session().status);
    h.state_mut().command("climate.clear", &json!(null)).unwrap();
    h.run_steps(3);
    h.get_by_label("Climate").click();
    h.run_steps(2);
    // Set gives what the fields show: 20 °C and 50 %, without a field changed.
    h.get_by_label("Set the inside climate").click();
    h.run_steps(3);
    assert_eq!(h.state().session().climate(), planck_thermogram::humidity::Climate::new(20.0, 50.0).ok());
    h.get_by_label("Dew point 9.3 °C");
    // In °F, the fields and the dew point follow.
    h.state_mut().command("view.unit", &json!({ "unit": "f" })).unwrap();
    h.run_steps(3);
    h.get_by_label("Dew point 48.7 °F");
    h.state_mut().command("view.unit", &json!({ "unit": "c" })).unwrap();
    h.run_steps(3);
    // Export › Surface humidity…: the TIFF the desktop writes, then the CSV.
    h.get_by_role_and_label(Role::Button, "Surface\nhumidity…").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::RadioButton, "TIFF, per cent (32-bit float)").click();
    h.get_by_role_and_label(Role::Button, "Download").click();
    h.run_steps(2);
    let d = h.state_mut().take_downloads();
    assert_eq!(d.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["wall-surface-humidity.tiff"]);
    assert_eq!(d[0].bytes, h.state().session().surface_humidity_bytes(None).unwrap());
    h.get_by_role_and_label(Role::Button, "Surface\nhumidity…").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::RadioButton, "CSV, per cent (text, for spreadsheets)").click();
    h.get_by_role_and_label(Role::Button, "Download").click();
    h.run_steps(2);
    assert_eq!(h.state_mut().take_downloads()[0].name, "wall-surface-humidity.csv");
    // Removed: the dew point goes, and the export with it.
    h.get_by_label("Remove the inside climate").click();
    h.run_steps(3);
    assert_eq!(h.state().session().climate(), None);
    assert!(h.query_by_label("Surface\nhumidity…").is_none());
}

#[test]
fn the_climate_card_gives_frsi_and_shows_the_surfaces_at_risk() {
    let mut h = harness(Start { browser: true, ..Start::default() });
    h.state_mut().open_files(vec![("wall.jpg".to_owned(), std::fs::read(testfile("flir_c2.jpg")).unwrap())]);
    settle(&mut h);
    for card in ["image", "histogram", "parameters"] {
        h.state_mut().command("ui.card", &json!({ "card": card, "on": false })).unwrap();
    }
    h.state_mut().command("measure.add", &json!({ "items": [{ "shape": [0, 0, 80, 60], "name": "Wall" }] })).unwrap();
    h.state_mut().command("climate.set", &json!({ "air": 35, "humidity": 60 })).unwrap();
    h.run_steps(3);
    let session = |h: &Harness<'_, App>| h.state().session().building().unwrap();
    // No outside air yet: no fRsi, its limit can't be given, and nothing to export.
    h.get_by_role_and_label(Role::Tab, "Export").click();
    h.run_steps(2);
    assert!(h.query_by_label("fRsi\nmap…").is_none());
    assert!(h.query_by_label_contains("Minimum fRsi").is_none());
    assert!(h.get_by_label("Give an fRsi limit").accesskit_node().is_disabled());
    // Switched on: 0 °C, 35 K below the inside air; the minimum fRsi shows, and the export.
    h.get_by_label("Give the outside air temperature").click();
    h.run_steps(3);
    assert_eq!(session(&h).outside_c, Some(0.0), "{}", h.state().session().status);
    assert!(h.query_by_label_contains("Minimum fRsi").is_some());
    assert!(h.query_by_label("fRsi\nmap…").is_some());
    // Each measurement's share at risk is in its row, the critical temperature under the limits.
    let crit = session(&h).critical_c().unwrap();
    assert!(h.query_by_label_contains(&format!("At risk at or below {crit:.1} °C")).is_some());
    let share = h.state().session().risk_shares()[0].unwrap();
    assert!(h.query_by_label_contains(&format!("at risk {share:.0} %")).is_some(), "{share}");
    // Shown on the picture.
    assert!(!h.state().session().risk_shown());
    h.get_by_label("Show the surfaces at risk").click();
    h.run_steps(3);
    assert!(h.state().session().risk_shown());
    // An fRsi limit: 0.7 to start with.
    h.get_by_label("Give an fRsi limit").click();
    h.run_steps(3);
    assert_eq!(session(&h).limits.frsi, Some(0.7));
    // A limit given by command past the field's steps is kept as it is when the card is drawn.
    h.state_mut().command("risk.set", &json!({ "frsi": 0.999, "humidity": 99.95 })).unwrap();
    h.run_steps(4);
    assert_eq!((session(&h).limits.frsi, session(&h).limits.humidity_pct), (Some(0.999), 99.95));
    h.state_mut().command("risk.set", &json!({ "frsi": 0.7, "humidity": 80 })).unwrap();
    h.run_steps(2);
    // Export › fRsi map…: the TIFF.
    h.get_by_role_and_label(Role::Button, "fRsi\nmap…").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::RadioButton, "TIFF, fRsi (32-bit float)").click();
    h.get_by_role_and_label(Role::Button, "Download").click();
    h.run_steps(2);
    let d = h.state_mut().take_downloads();
    assert_eq!(d.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["wall-frsi.tiff"]);
    assert_eq!(d[0].bytes, h.state().session().frsi_bytes(None).unwrap());
    // A new inside air typed keeps the outside air: "21" is given at Enter, not as 2 °C on the way (which is too cold
    // for 0 °C outside and would be refused).
    h.get_by_label("Inside air temperature").click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label("Inside air temperature").type_text("21");
    h.run_steps(2);
    assert_eq!(session(&h).climate.air_c, 35.0, "not given while typing");
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!((session(&h).climate.air_c, session(&h).outside_c), (21.0, Some(0.0)), "{}", h.state().session().status);
    // Switched off: the outside air goes, the export with it; the fRsi limit given stays, and can still be removed.
    h.get_by_label("Give the outside air temperature").click();
    h.run_steps(3);
    assert_eq!(session(&h).outside_c, None);
    assert!(h.query_by_label("fRsi\nmap…").is_none());
    assert_eq!(session(&h).limits.frsi, Some(0.7), "kept");
    h.get_by_label("Give an fRsi limit").click();
    h.run_steps(3);
    assert_eq!(session(&h).limits.frsi, None);
}

#[test]
fn the_about_window_names_the_version_copyright_and_licence() {
    let mut h = harness(Start::default());
    h.run_steps(2);
    h.state_mut().command("ui.about", &serde_json::Value::Null).unwrap();
    h.run_steps(2);
    h.get_by_label(&format!("planck {}", env!("CARGO_PKG_VERSION")));
    h.get_by_label("© 2026 Dominik Strebel and planck contributors");
    h.get_by_label("MIT OR Apache-2.0");
    // As the MIT licence names the holders.
    let licence = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../LICENSE-MIT")).unwrap();
    assert!(licence.contains("Copyright (c) 2026 Dominik Strebel and planck contributors"));
}

#[test]
fn an_alarm_checks_frsi_or_the_difference_to_the_inside_air_once_a_climate_is_given() {
    use planck_thermogram::threshold::On;
    // 16 × 10, each pixel 20 °C + its column: Box (columns 2 to 4) at 22 to 24 °C, Hot (column 12) at 32 °C.
    let dir = temp_dir("alarms-insulation");
    #[allow(clippy::cast_precision_loss)]
    let celsius: Vec<f32> = (0..160).map(|i| 20.0 + (i % 16) as f32).collect();
    let t = planck_thermogram::Thermogram::new(16, 10, celsius, planck_thermogram::SourceFormat::Tiff).unwrap();
    planck_thermogram::plain::write_tiff(&t, &dir.join("a.tiff")).unwrap();
    let mut h = harness(Start { file: Some(dir.join("a.tiff")), ..Start::default() });
    settle(&mut h);
    for card in ["image", "histogram"] {
        h.state_mut().command("ui.card", &json!({ "card": card, "on": false })).unwrap();
    }
    h.state_mut()
        .command("measure.add", &json!({ "items": [{ "shape": [2, 2, 3, 2], "name": "Box" }, { "shape": [12.5, 4.5], "name": "Hot" }] }))
        .unwrap();
    h.state_mut().command("measure.addThreshold", &json!({ "below": 25 })).unwrap();
    h.run_steps(2);
    let alarms = |h: &Harness<'_, App>| h.state().session().alarms();
    // Without a climate, no menu: the temperature is all it can check.
    assert!(h.query_by_label("What of it T1 checks").is_none());
    // 30 °C inside, 10 °C outside: the menu, fRsi chosen keeps the limit where it lies (25 °C is fRsi 0.75).
    h.state_mut().command("climate.set", &json!({ "air": 30, "humidity": 50, "outside": 10 })).unwrap();
    h.run_steps(2);
    h.get_by_label("What of it T1 checks").click();
    h.run_steps(2);
    h.get_by_label("fRsi").click();
    h.run_steps(3);
    assert_eq!((alarms(&h)[0].0.on, alarms(&h)[0].0.limit), (On::Frsi, 0.75));
    assert_eq!((mark(&h, "Box").as_deref(), mark(&h, "Hot")), (Some("▼"), None), "Box's min fRsi 0.6");
    // A limit typed in fRsi, given at Enter.
    h.get_by_label("The limit of T1").click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.get_by_label("The limit of T1").type_text("0.55");
    h.run_steps(1);
    assert_eq!(alarms(&h)[0].0.limit, 0.75, "not while typing");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(alarms(&h)[0].0.limit, 0.55);
    assert_eq!(mark(&h, "Box"), None);
    // The difference to the inside air, shown as a span in °F: -8 K is -14.4 °F.
    h.state_mut().command("measure.setThreshold", &json!({ "index": 0, "on": "insideDifference", "below": -8 })).unwrap();
    h.state_mut().command("view.unit", &json!({ "unit": "f" })).unwrap();
    h.run_steps(2);
    assert_eq!(h.get_by_label("The limit of T1").accesskit_node().value().as_deref(), Some("-14.4 °F"));
    assert_eq!(mark(&h, "Box"), None, "Box's min is 22 °C, 8 K below: at -8 K, not past it");
    // Typed in °F, back in kelvin exactly: -18 °F is -10 K, not -10.000000265.
    h.get_by_label("The limit of T1").click();
    h.run_steps(2);
    h.get_by_label("The limit of T1").type_text("-18");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(alarms(&h)[0].0.limit, -10.0);
    assert_eq!(h.get_by_label("The limit of T1").accesskit_node().value().as_deref(), Some("-18.0 °F"));
    // Without the outside air, fRsi can't be chosen; without any climate the alarm says so.
    h.state_mut().command("climate.set", &json!({ "air": 30, "humidity": 50, "outside": null })).unwrap();
    h.run_steps(2);
    h.get_by_label("What of it T1 checks").click();
    h.run_steps(2);
    assert!(h.get_by_label("fRsi").accesskit_node().is_disabled());
    h.key_press(Key::Escape);
    h.state_mut().command("climate.clear", &serde_json::Value::Null).unwrap();
    h.run_steps(2);
    assert!(h.query_by_label("no climate").is_some());
    assert!(h.query_by_label("What of it T1 checks").is_some(), "kept, to change back");
    // Without the climate, back to the temperature can't keep the limit: not offered.
    h.get_by_label("What of it T1 checks").click();
    h.run_steps(2);
    assert!(h.get_by_label("temperature").accesskit_node().is_disabled());
}

#[test]
fn the_tool_pane_shows_with_a_file_and_its_choice_is_kept() {
    let dir = temp_dir("tool-pane");
    let prefs = dir.join("prefs.json");
    let mut h = harness(Start { prefs: Some(prefs.clone()), ..Start::default() });
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::Button, "Select tool").is_none(), "no file, no pane");
    let mut h = harness(Start { prefs: Some(prefs.clone()), file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    assert!(h.get_by_role_and_label(Role::Button, "Select tool").rect().right() <= TOOL_PANE);
    h.state_mut().command("ui.tools", &json!({ "on": false })).unwrap();
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::Button, "Select tool").is_none());
    assert!(std::fs::read_to_string(&prefs).unwrap().contains("\"toolPane\": false"));
    let mut h = harness(Start { prefs: Some(prefs), file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    assert!(h.query_by_role_and_label(Role::Button, "Select tool").is_none(), "still hidden");
}

#[test]
fn the_spot_box_and_ellipse_tools_place_and_draw_and_stay_chosen() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    let kinds =
        |h: &Harness<'_, App>| -> Vec<&'static str> { h.state().session().doc().unwrap().measurements.iter().map(|m| m.shape.prefix()).collect() };
    // Spot: a click places one; again, another.
    h.key_press(Key::S);
    h.run_steps(2);
    click_at(&mut h, egui::pos2(300.0, 350.0));
    h.run_steps(2);
    click_at(&mut h, egui::pos2(520.0, 450.0));
    h.run_steps(2);
    assert_eq!(kinds(&h), ["Sp", "Sp"]);
    // Box: two drags, two boxes; one starting on the first spot draws too, moving nothing.
    let spot = h.state().session().doc().unwrap().measurements[0].shape.clone();
    h.key_press(Key::B);
    h.run_steps(2);
    drag(&mut h, egui::pos2(300.0, 350.0), egui::pos2(400.0, 420.0));
    drag(&mut h, egui::pos2(560.0, 330.0), egui::pos2(620.0, 380.0));
    assert_eq!(kinds(&h), ["Sp", "Sp", "Bx", "Bx"]);
    assert_eq!(h.state().session().doc().unwrap().measurements[0].shape, spot);
    // Ellipse, by its key and by the regions' flyout.
    h.key_press(Key::E);
    h.run_steps(2);
    drag(&mut h, egui::pos2(330.0, 470.0), egui::pos2(420.0, 520.0));
    assert_eq!(kinds(&h).last(), Some(&"El"));
    let planck_thermogram::Shape::Ellipse { x1, y1, x2, y2 } = h.state().session().doc().unwrap().measurements[4].shape else { unreachable!() };
    assert!(x2 - x1 > 5.0 && y2 - y1 > 3.0, "the dragged size: {x1},{y1} {x2},{y2}");
    // Under Box, Ctrl+Shift+drag still draws a box (the ellipse's modifiers are Select's).
    h.key_press(Key::B);
    h.run_steps(2);
    drag_with(&mut h, egui::pos2(460.0, 470.0), egui::pos2(520.0, 510.0), egui::Modifiers::COMMAND | egui::Modifiers::SHIFT);
    assert_eq!(kinds(&h).last(), Some(&"Bx"));
    h.state_mut().command("measure.remove", &json!({ "index": 5 })).unwrap();
    h.key_press(Key::E);
    h.run_steps(2);
    // A click without a drag draws nothing.
    click_at(&mut h, egui::pos2(450.0, 300.0));
    h.run_steps(2);
    assert_eq!(kinds(&h).len(), 5);
    // The regions' slot shows the ellipse now; its flyout chooses the box again.
    h.get_by_role_and_label(Role::Button, "Ellipse tool").click_secondary();
    h.run_steps(2);
    h.get_by_label("Box").click();
    h.run_steps(2);
    assert_eq!(h.state().tool(), "box");
}

#[test]
fn the_hand_pans_over_a_measurement_and_space_held_is_the_hand() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("measure.add", &json!({ "items": [{ "shape": [10, 10, 70, 50] }] })).unwrap();
    h.state_mut().command("ui.zoomIn", &json!(null)).unwrap();
    h.run_steps(2);
    let shape = |h: &Harness<'_, App>| h.state().session().doc().unwrap().measurements[0].shape.clone();
    let before = shape(&h);
    let reading = |h: &mut Harness<'_, App>, at: egui::Pos2| {
        h.hover_at(at);
        h.run_steps(2);
        h.state().cursor_reading().map(str::to_owned)
    };
    let at = egui::pos2(450.0, 400.0);
    let was = reading(&mut h, at);
    h.key_press(Key::H);
    h.run_steps(2);
    drag(&mut h, at, at + egui::vec2(80.0, 40.0));
    assert_eq!(shape(&h), before, "the measurement stays");
    assert_ne!(reading(&mut h, at), was, "the picture moved under the pointer");
    // Back to Select; with Space held, a drag pans as well.
    h.key_press(Key::A);
    h.run_steps(2);
    let was = reading(&mut h, at);
    h.key_down(Key::Space);
    h.run_steps(1);
    drag(&mut h, at, at - egui::vec2(80.0, 40.0));
    h.key_up(Key::Space);
    h.run_steps(2);
    assert_eq!(shape(&h), before);
    assert_ne!(reading(&mut h, at), was);
    assert_eq!(h.state().tool(), "select");
}

#[test]
fn the_zoom_tool_zooms_in_on_a_click_and_out_with_alt() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    let zoom = |h: &Harness<'_, App>| -> f32 {
        let texts: Vec<String> =
            h.query_all_by_label_contains(" %").filter_map(|n| n.value().or_else(|| n.accesskit_node().label().map(|l| l.to_string()))).collect();
        let [one] = texts.as_slice() else { panic!("{texts:?}") };
        one.trim_end_matches(" %").parse().unwrap()
    };
    let fit = zoom(&h);
    h.key_press(Key::Z);
    h.run_steps(2);
    click_at(&mut h, egui::pos2(450.0, 400.0));
    h.run_steps(2);
    let bigger = zoom(&h);
    assert!(bigger > fit * 1.5, "{fit} → {bigger}");
    for pressed in [true, false] {
        h.event_modifiers(
            egui::Event::PointerButton {
                pos: egui::pos2(450.0, 400.0),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::ALT,
            },
            egui::Modifiers::ALT,
        );
    }
    h.run_steps(2);
    assert!(zoom(&h) < bigger, "Alt+click zooms out");
    // A dragged rectangle: zoomed to fit it, closer still.
    drag(&mut h, egui::pos2(400.0, 380.0), egui::pos2(460.0, 420.0));
    assert!(zoom(&h) > bigger, "{}", zoom(&h));
    assert!(h.state().session().doc().unwrap().measurements.is_empty(), "zooming adds nothing");
}

#[test]
fn a_measurement_tool_draws_its_own_cursor_over_the_picture() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    let cursor = |h: &mut Harness<'_, App>, at: egui::Pos2| {
        h.hover_at(at);
        h.run_steps(2);
        h.output().platform_output.cursor_icon
    };
    let over = egui::pos2(450.0, 400.0);
    assert_eq!(cursor(&mut h, over), egui::CursorIcon::Crosshair, "Select: the system's");
    for key in [Key::S, Key::B, Key::L, Key::Z] {
        h.key_press(key);
        h.run_steps(2);
        assert_eq!(cursor(&mut h, over), egui::CursorIcon::None, "{key:?}: drawn by planck");
    }
    // Off the picture (over the pane), the system's again.
    assert_ne!(cursor(&mut h, egui::pos2(TOOL_PANE / 2.0, 700.0)), egui::CursorIcon::None);
    h.key_press(Key::H);
    h.run_steps(2);
    assert_eq!(cursor(&mut h, over), egui::CursorIcon::Grab);
}

#[test]
fn on_the_visible_photo_only_the_measurement_tools_wait() {
    let dir = temp_dir("tools-visible");
    let mut h = harness(Start { file: Some(radiometric(&dir)), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("ui.tool", &json!({ "tool": "box" })).unwrap();
    h.state_mut().command("view.mode", &json!({ "mode": "visible" })).unwrap();
    h.run_steps(2);
    // The Box tool can't draw there: back to Select, and what the status bar said stays.
    assert_eq!(h.state().tool(), "select");
    assert!(!h.state().session().status.contains("Esc: the Select tool"), "{}", h.state().session().status);
    // Hand and Zoom (and Select) still can be chosen; a measurement tool can't.
    for tool in ["hand", "zoom", "select"] {
        h.state_mut().command("ui.tool", &json!({ "tool": tool })).unwrap();
        assert_eq!(h.state().tool(), tool);
    }
    assert!(h.state_mut().command("ui.tool", &json!({ "tool": "spot" })).is_err());
    h.key_press(Key::H);
    h.run_steps(2);
    assert_eq!(h.state().tool(), "hand", "by its key too");
    assert!(!h.get_by_role_and_label(Role::Button, "Zoom tool").accesskit_node().is_disabled());
    assert!(h.get_by_role_and_label(Role::Button, "Spot tool").accesskit_node().is_disabled());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_double_click_ending_a_line_begins_no_other_and_choosing_the_tool_again_keeps_a_shape() {
    let mut h = quick_harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    let count = |h: &Harness<'_, App>| h.state().session().doc().unwrap().measurements.len();
    h.key_press(Key::L);
    h.run_steps(2);
    let (a, b) = (egui::pos2(300.0, 350.0), egui::pos2(450.0, 380.0));
    click_at(&mut h, a);
    h.run_steps(2);
    // Its end double-clicked: the first click ends it, the second, there at once, begins nothing.
    quick_double_click(&mut h, b);
    assert_eq!(count(&h), 1);
    h.key_press(Key::Escape); // its profile
    h.run_steps(2);
    let (c, d) = (egui::pos2(320.0, 450.0), egui::pos2(520.0, 470.0));
    for p in [c, d] {
        click_at(&mut h, p);
        h.run_steps(2);
    }
    assert_eq!(count(&h), 2);
    let second = path_of(&h, 1);
    let first = path_of(&h, 0);
    assert!(second[0].1 > first[1].1 + 5.0, "the second line starts at c, not at b: {first:?} {second:?}");
    h.key_press(Key::Escape);
    h.run_steps(2);
    // A polyline begun, its tool chosen again (its key, its slot): the points stay.
    h.key_press(Key::P);
    h.run_steps(2);
    for p in [egui::pos2(300.0, 300.0), egui::pos2(400.0, 320.0)] {
        click_at(&mut h, p);
        h.run_steps(2);
    }
    h.key_press(Key::P);
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Polyline tool").click();
    h.run_steps(2);
    click_at(&mut h, egui::pos2(500.0, 300.0));
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(count(&h), 3);
    assert_eq!(path_of(&h, 2).len(), 3);
}

#[test]
fn the_wand_tolerance_changed_leaves_the_report_shown_and_a_field_keeps_its_letters() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    h.key_press(Key::W);
    h.run_steps(2);
    h.state_mut().command("ui.report", &json!({ "on": true })).unwrap();
    h.run_steps(2);
    h.state_mut().command("ui.wand", &json!({ "tolerance": 4 })).unwrap();
    h.run_steps(2);
    assert!(h.query_by_label("Report page").is_some(), "still shown");
    assert_eq!(h.state().tool(), "wand");
    h.state_mut().command("ui.report", &json!({ "on": false })).unwrap();
    h.run_steps(2);
    // Typing into a field chooses no tool.
    h.get_by_role_and_label(Role::Tab, "Measure").click();
    h.run_steps(2);
    h.get_by_label("Wand tolerance").click();
    h.run_steps(2);
    h.key_press(Key::B);
    h.run_steps(2);
    assert_eq!(h.state().tool(), "wand");
}

/// A harness whose frames are 50 ms apart, so two clicks a frame apart are as quick as a double-click.
fn quick_harness(start: Start) -> Harness<'static, App> {
    Harness::builder()
        .with_size(egui::vec2(1200.0, 800.0))
        .with_step_dt(0.05)
        .allow_missing_glyphs()
        .with_context_setup(|ctx| ctx.add_font_provider(Arc::new(SystemFontProvider::new())))
        .build_eframe(move |_| App::new(start))
}

/// A double-click as a mouse sends it to a `quick_harness`: the second click a frame after the first.
fn quick_double_click(h: &mut Harness<'_, App>, at: egui::Pos2) {
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(1);
    for _ in 0..2 {
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        }
        h.step();
    }
    h.run_steps(2);
}

#[test]
fn a_polygon_closed_by_a_double_click_on_its_first_corner_says_it_was_added() {
    let mut h = quick_harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    h.key_press(Key::G);
    h.run_steps(2);
    let corners = [egui::pos2(300.0, 330.0), egui::pos2(460.0, 340.0), egui::pos2(470.0, 450.0)];
    for p in corners {
        click_at(&mut h, p);
        h.run_steps(2);
    }
    quick_double_click(&mut h, corners[0]);
    let doc = h.state().session().doc().unwrap();
    assert_eq!(doc.measurements.len(), 1);
    assert!(h.state().session().status.starts_with("Added"), "{}", h.state().session().status);
    assert_eq!(h.state().tool(), "polygon");
    // Both clicks in one frame (as egui may see them): the same.
    h.state_mut().command("measure.remove", &json!({ "index": 0 })).unwrap();
    h.run_steps(2);
    for p in corners {
        click_at(&mut h, p);
        h.run_steps(2);
    }
    double_click_at(&mut h, corners[0]);
    assert_eq!(h.state().session().doc().unwrap().measurements.len(), 1);
    assert!(h.state().session().status.starts_with("Added"), "{}", h.state().session().status);
}

#[test]
fn another_file_lets_a_shape_begun_go_quietly_and_a_held_zoom_click_zooms() {
    let dir = temp_dir("tools-quiet");
    png16(&dir.join("a.png"), 20.0);
    png16(&dir.join("b.png"), 30.0);
    let mut h = harness(Start { file: Some(dir.join("a.png")), ..Start::default() });
    settle(&mut h);
    h.key_press(Key::G);
    h.run_steps(2);
    for p in [egui::pos2(300.0, 330.0), egui::pos2(460.0, 340.0)] {
        click_at(&mut h, p);
        h.run_steps(2);
    }
    h.state_mut().command("file.next", &json!(null)).unwrap();
    settle(&mut h);
    assert!(h.state().session().doc().unwrap().path.ends_with("b.png"));
    assert!(!h.state().session().status.contains("cancelled"), "{}", h.state().session().status);
    assert_eq!(h.state().tool(), "polygon");
    // The corners clicked on a.png didn't come along: three on b.png make a polygon of three.
    for p in [egui::pos2(320.0, 420.0), egui::pos2(480.0, 430.0), egui::pos2(400.0, 520.0)] {
        click_at(&mut h, p);
        h.run_steps(2);
    }
    h.key_press(Key::Enter);
    h.run_steps(2);
    let shape = h.state().session().doc().unwrap().measurements[0].shape.clone();
    assert!(matches!(shape, planck_thermogram::Shape::Polygon { ref points } if points.len() == 3), "{shape:?}");
    // The Zoom tool, pressed and held still (a drag to egui): zooms in as a click does.
    let zoom = |h: &Harness<'_, App>| -> f32 {
        let texts: Vec<String> =
            h.query_all_by_label_contains(" %").filter_map(|n| n.value().or_else(|| n.accesskit_node().label().map(|l| l.to_string()))).collect();
        let [one] = texts.as_slice() else { panic!("{texts:?}") };
        one.trim_end_matches(" %").parse().unwrap()
    };
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    h.key_press(Key::Z);
    h.run_steps(2);
    let before = zoom(&h);
    let at = egui::pos2(450.0, 400.0);
    h.hover_at(at);
    h.run_steps(1);
    h.drag_at(at);
    h.run_steps(6);
    h.drop_at(at + egui::vec2(1.0, 1.0));
    h.run_steps(2);
    assert!(zoom(&h) > before * 1.5, "{before} → {}", zoom(&h));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_measurement_tool_waits_while_a_folder_search_looks() {
    let dir = temp_dir("tools-search");
    let t = planck_thermogram::Thermogram::new(16, 10, vec![20.0; 160], planck_thermogram::SourceFormat::Tiff).unwrap();
    planck_thermogram::plain::write_tiff(&t, &dir.join("a.tiff")).unwrap();
    std::fs::write(dir.join("b.tiff"), b"not a thermogram").unwrap();
    let mut h = harness(Start { file: Some(dir.join("a.tiff")), ..Start::default() });
    settle(&mut h);
    for (key, waits) in [(Key::S, true), (Key::B, true), (Key::L, true), (Key::H, false), (Key::Z, false)] {
        h.key_press(key);
        h.run_steps(2);
        h.state_mut().command("file.next", &json!(null)).unwrap();
        assert_eq!(!h.state().tool_ready(), waits, "{key:?} while the folder is searched");
        settle(&mut h);
        assert!(h.state().tool_ready(), "{key:?} after");
    }
    // A polygon begun: Enter while the folder is searched adds nothing to the file being left; after, it ends it.
    let count = |h: &Harness<'_, App>| h.state().session().doc().unwrap().measurements.len();
    h.key_press(Key::G);
    h.run_steps(2);
    let pane = h.get_by_label("Image").rect();
    let mid = egui::pos2((TOOL_PANE + pane.left() - 12.0) / 2.0, 450.0);
    for d in [egui::vec2(-80.0, -40.0), egui::vec2(80.0, -40.0), egui::vec2(0.0, 60.0)] {
        click_at(&mut h, mid + d);
        h.run_steps(2);
    }
    h.state_mut().command("file.next", &json!(null)).unwrap();
    h.key_press(Key::Enter);
    h.step();
    assert_eq!(count(&h), 0, "{}", h.state().session().status);
    settle(&mut h);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(count(&h), 1, "{}", h.state().session().status);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_zoom_rectangle_begun_on_one_file_is_not_zoomed_to_on_the_next() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    let zoom = |h: &Harness<'_, App>| -> String {
        h.query_all_by_label_contains(" %").filter_map(|n| n.value().or_else(|| n.accesskit_node().label().map(|l| l.to_string()))).collect()
    };
    h.key_press(Key::Z);
    h.run_steps(2);
    let (a, b) = (egui::pos2(400.0, 380.0), egui::pos2(470.0, 430.0));
    h.hover_at(a);
    h.run_steps(1);
    h.drag_at(a);
    h.run_steps(1);
    h.hover_at(b);
    h.run_steps(1);
    // Another file while the button is held; let go after.
    h.state_mut().command("file.next", &json!(null)).unwrap();
    settle(&mut h);
    let fitted = zoom(&h);
    h.drop_at(b);
    h.run_steps(2);
    assert_eq!(zoom(&h), fitted, "the next file stays fitted");
    assert_eq!(h.state().tool(), "zoom");
}

#[test]
fn a_wand_command_refused_changes_neither_tolerance_nor_tool() {
    let mut h = harness(Start { file: Some(testfile("flir_c2.jpg")), ..Start::default() });
    settle(&mut h);
    h.get_by_role_and_label(Role::Tab, "Measure").click();
    h.run_steps(2);
    let field = |h: &Harness<'_, App>| h.get_by_label("Wand tolerance").value().unwrap_or_default();
    let before = field(&h);
    assert!(h.state_mut().command("ui.wand", &json!({ "tolerance": 7, "on": "yes" })).is_err());
    h.run_steps(2);
    assert_eq!(field(&h), before);
    assert_eq!(h.state().tool(), "select");
    h.state_mut().command("ui.wand", &json!({ "tolerance": 7, "on": true })).unwrap();
    h.run_steps(2);
    assert_ne!(field(&h), before, "taken when all of it is good");
    assert_eq!(h.state().tool(), "wand");
}

/// A file dropped on the window, as from the desktop.
#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

/// a.jpg (with changes) shown while b.jpg, browsed to, is read; then `ask` (which asks to save) is done.
fn ask_while_a_browse_reads(name: &str, ask: impl FnOnce(&mut Harness<'_, App>, &Path)) -> (Harness<'static, App>, PathBuf) {
    let dir = temp_dir(name);
    let made = radiometric(&dir);
    std::fs::rename(&made, dir.join("a.jpg")).unwrap();
    std::fs::copy(dir.join("a.jpg"), dir.join("c.jpg")).unwrap();
    std::fs::copy(dir.join("a.jpg"), dir.join("b.jpg")).unwrap();
    let mut h = harness(Start { file: Some(dir.join("a.jpg")), ..Start::default() });
    settle(&mut h);
    // An analysis of a.jpg saved aside (for an analysis given alone), then a change not saved.
    h.state_mut().command("measure.add", &json!({ "items": [{ "shape": "10,10" }] })).unwrap();
    std::fs::create_dir_all(dir.join("aside")).unwrap();
    h.state_mut().command("analysis.save", &json!({ "path": dir.join("aside/a.jpg.planck.json") })).unwrap();
    h.state_mut().command("measure.add", &json!({ "items": [{ "shape": "20,20" }] })).unwrap();
    h.run_steps(2);
    // Next, its question let go of: b.jpg is being read (held so, however fast), a.jpg (with its changes) shown.
    h.state_mut().hold_background(true);
    h.key_press(Key::PageDown);
    h.run_steps(3);
    h.get_by_role_and_label(Role::Button, "Don't save").click();
    h.run_steps(1);
    ask(&mut h, &dir);
    h.run_steps(1);
    assert!(
        h.state().session().doc().is_some_and(|d| d.path.ends_with("a.jpg")) && h.query_by_label("Don't save").is_some(),
        "the premise: the read outlasts the question"
    );
    h.state_mut().hold_background(false);
    let start = std::time::Instant::now();
    while !h.state().session().doc().is_some_and(|d| !d.path.ends_with("a.jpg")) {
        assert!(start.elapsed() < std::time::Duration::from_secs(60), "the browse never ended");
        h.run_steps(1);
    }
    settle(&mut h);
    (h, dir)
}

/// A close asked about while an earlier browse still reads the next file: when that file shows, the question about
/// the one before goes, and the file now shown is not closed by an answer meant for the other. A file dropped to open
/// meanwhile opens then. While the question is up, → and Ctrl+S wait for it.
#[test]
fn a_question_about_the_file_before_goes_when_a_browse_shows_the_next() {
    // Closing a.jpg: b.jpg, shown under the question, stays open.
    let (h, dir) = ask_while_a_browse_reads("close-under-browse", |h, _| h.key_press_modifiers(egui::Modifiers::COMMAND, Key::W));
    assert!(h.query_by_label("Don't save").is_none(), "the question about a.jpg went with it");
    assert!(h.state().session().doc().is_some_and(|d| d.path.ends_with("b.jpg")));
    let _ = std::fs::remove_dir_all(&dir);
    // A file dropped to open names its own way: it opens once b.jpg (without changes) is shown, asking nothing.
    let (h, dir) = ask_while_a_browse_reads("drop-under-browse", |h, dir| {
        h.input_mut().dropped_files.push(Arc::new(Dropped(dir.join("c.jpg"))));
    });
    assert!(h.query_by_label("Don't save").is_none());
    assert!(h.state().session().doc().is_some_and(|d| d.path.ends_with("c.jpg")), "{}", h.state().session().status);
    let _ = std::fs::remove_dir_all(&dir);
    // An analysis given alone (a browser's pick) was for a.jpg: it goes, not applied to b.jpg (the same picture).
    let (h, dir) = ask_while_a_browse_reads("analysis-under-browse", |h, dir| {
        let bytes = std::fs::read(dir.join("aside/a.jpg.planck.json")).unwrap();
        h.state_mut().open_files(vec![("a.jpg.planck.json".to_owned(), bytes)]);
    });
    assert!(h.query_by_label("Don't save").is_none());
    let doc = h.state().session().doc().unwrap();
    assert!(doc.path.ends_with("b.jpg") && doc.measurements.is_empty(), "{}", h.state().session().status);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_thermal_image_tabs_x_closes_the_file_and_its_report_asking_first_to_save() {
    let dir = temp_dir("close-file");
    let made = radiometric(&dir);
    std::fs::rename(&made, dir.join("a.jpg")).unwrap();
    std::fs::copy(dir.join("a.jpg"), dir.join("b.jpg")).unwrap();
    let mut h = harness(Start { file: Some(dir.join("a.jpg")), ..Start::default() });
    settle(&mut h);
    // The report open beside it; a change not saved.
    h.state_mut().command("ui.report", &json!({ "on": true })).unwrap();
    h.run_steps(2);
    h.state_mut().command("measure.add", &json!({ "items": [{ "shape": "10,10" }] })).unwrap();
    h.run_steps(2);
    assert!(h.state().session().unsaved());
    // The × asks first; Cancel keeps all.
    h.get_by_role_and_label(Role::Button, "Close the file").click();
    // A frame to ask, one for the question to show.
    h.run_steps(3);
    assert!(h.state().session().doc().is_some());
    // Behind the question, → and Ctrl+S wait for its answer.
    h.key_press(Key::PageDown);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::S);
    h.run_steps(3);
    assert!(h.state().session().doc().is_some_and(|d| d.path.ends_with("a.jpg")));
    assert!(h.state().session().unsaved());
    h.get_by_role_and_label(Role::Button, "Cancel").click();
    h.run_steps(2);
    assert!(h.state().session().doc().is_some());
    assert!(h.query_by_label("Report page").is_some());
    // Let go of: the file closes, its report and the tabs with it, and no folder is browsed.
    h.get_by_role_and_label(Role::Button, "Close the file").click();
    h.run_steps(3);
    // → behind it doesn't swap the close asked about for the next file.
    h.key_press(Key::PageDown);
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Don't save").click();
    h.run_steps(2);
    assert!(h.state().session().doc().is_none(), "{}", h.state().session().status);
    assert_eq!(h.state().session().status, "Closed a.jpg");
    assert!(h.query_by_role_and_label(Role::Tab, "Thermal image").is_none());
    assert!(h.query_by_role_and_label(Role::Tab, "Report").is_none());
    assert!(h.query_by_role_and_label(Role::Button, "Select tool").is_none());
    assert!(h.state().session().folder().is_empty(), "no folder is browsed");
    // No report to show without a file; the next file opens on its thermal image.
    assert!(h.state_mut().command("ui.report", &serde_json::json!({"on": true})).is_err());
    // The next file opens on its thermal image, without the report.
    h.state_mut().command("file.open", &json!({ "path": dir.join("b.jpg") })).unwrap();
    settle(&mut h);
    assert!(h.query_by_label("Report page").is_none());
    assert!(h.query_by_role_and_label(Role::Tab, "Report").is_none());
    // In a field Ctrl+W is the field's (it deletes a word): the file stays.
    h.state_mut().command("ui.report", &json!({ "on": true })).unwrap();
    h.run_steps(2);
    h.get_by_label("Report notes").focus();
    h.run_steps(2);
    assert!(h.ctx.memory(|m| m.focused()).is_some());
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::W);
    h.run_steps(2);
    assert!(h.state().session().doc().is_some(), "{}", h.state().session().status);
    h.key_press(Key::Escape);
    h.run_steps(2);
    // Ctrl+Shift+W is not Ctrl+W.
    h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::W);
    h.run_steps(2);
    assert!(h.state().session().doc().is_some());
    // Behind the shortcuts window (as the macOS menu's Close too), nothing closes.
    h.state_mut().command("ui.shortcuts", &serde_json::Value::Null).unwrap();
    h.run_steps(2);
    assert!(h.state().disabled_reason("file.close", &serde_json::Value::Null).is_some());
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::W);
    h.run_steps(2);
    assert!(h.state().session().doc().is_some());
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(h.state().disabled_reason("file.close", &serde_json::Value::Null).is_none());
    // Ctrl+W closes it too (nothing to save: no question); then nothing to close.
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::W);
    h.run_steps(2);
    assert!(h.state().session().doc().is_none());
    assert!(h.state_mut().command("file.close", &serde_json::Value::Null).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The Report tab open, the window large enough for its page; the layout's way to get at the page.
fn report_harness(file: &Path) -> Harness<'static, App> {
    let mut h = harness(Start { file: Some(file.to_path_buf()), ..Start::default() });
    h.set_size(egui::vec2(1200.0, 1000.0));
    settle(&mut h);
    h.state_mut().command("ui.report", &json!({ "on": true })).unwrap();
    h.run_steps(4);
    h
}

fn layout(h: &Harness<'_, App>) -> planck_engine::report::Layout {
    h.state().session().report_layout().unwrap()
}

/// Where `[x, y]` millimetres on the report's page is on the screen.
fn on_page(h: &Harness<'_, App>, [x, y]: [f32; 2]) -> egui::Pos2 {
    let page = h.get_by_label("Report page").rect();
    page.min + egui::vec2(x, y) * (page.width() / layout(h).size_mm().0)
}

/// Presses at `from` and moves to `to`, the button held down.
fn press_and_move(h: &mut Harness<'_, App>, from: egui::Pos2, to: egui::Pos2) {
    h.hover_at(from);
    h.run_steps(1);
    h.drag_at(from);
    h.run_steps(1);
    for i in 1..=6 {
        h.hover_at(from + (to - from) * (i as f32 / 6.0));
        h.run_steps(1);
    }
}

fn close_mm(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 0.6)
}

#[test]
fn on_the_report_tab_a_block_tool_draws_blocks_with_a_drag_or_places_one_with_a_click() {
    use planck_engine::report::Kind;
    let mut h = report_harness(&testfile("flir_c2.jpg"));
    // The page's tools in place of the picture's.
    assert!(h.query_by_role_and_label(Role::Button, "Spot tool").is_none());
    assert!(h.get_by_role_and_label(Role::Button, "Select tool").rect().right() <= TOOL_PANE);
    let n = layout(&h).blocks.len();
    // Chosen: nothing is added yet.
    h.get_by_role_and_label(Role::Button, "Title block tool").click();
    h.run_steps(2);
    assert_eq!(layout(&h).blocks.len(), n);
    assert_eq!(h.state().report_tool(), Some(Kind::Title));
    // A drag draws one where it went; it is chosen.
    let (a, b) = (on_page(&h, [20.0, 30.0]), on_page(&h, [100.0, 50.0]));
    drag(&mut h, a, b);
    let l = layout(&h);
    assert_eq!(l.blocks.len(), n + 1, "{}", h.state().session().status);
    let last = l.blocks.last().unwrap();
    assert_eq!(last.kind, Kind::Title);
    assert!(close_mm(last.at, [20.0, 30.0, 80.0, 20.0]), "{:?}", last.at);
    assert!(h.query_by_label("Title block").is_some());
    // The tool stays: another, drawn from its lower right corner up.
    let (a, b) = (on_page(&h, [150.0, 200.0]), on_page(&h, [60.0, 120.0]));
    drag(&mut h, a, b);
    assert!(close_mm(layout(&h).blocks.last().unwrap().at, [60.0, 120.0, 90.0, 80.0]), "{:?}", layout(&h).blocks.last().unwrap().at);
    // A click: its usual size, its top left corner there.
    let at = on_page(&h, [30.0, 220.0]);
    click_at(&mut h, at);
    h.run_steps(2);
    let l = layout(&h);
    assert_eq!(l.blocks.len(), n + 3);
    let at = l.blocks.last().unwrap().at;
    assert!((at[0] - 30.0).abs() <= 0.6 && (at[1] - 220.0).abs() <= 0.6 && at[3] > 5.0, "{at:?}");
    // Past the page's edge: kept on it.
    let (pw, ph) = l.size_mm();
    let page = h.get_by_label("Report page").rect();
    let a = on_page(&h, [pw - 40.0, ph - 30.0]);
    drag(&mut h, a, page.max + egui::vec2(40.0, 40.0));
    let at = layout(&h).blocks.last().unwrap().at;
    assert!(close_mm(at, [pw - 40.0, ph - 30.0, 40.0, 30.0]), "{at:?}");
    // A drag smaller than 5 mm both ways: a click, its usual size where it was pressed.
    let (a, b) = (on_page(&h, [40.0, 100.0]), on_page(&h, [42.0, 102.0]));
    drag(&mut h, a, b);
    let at = layout(&h).blocks.last().unwrap().at;
    // (Its usual width keeps it on the page: moved left as needed.)
    assert!((at[0] - 40.0_f32.min(pw - at[2])).abs() <= 0.6 && (at[1] - 100.0).abs() <= 0.6 && at[3] > 5.0, "{at:?}");
    // Thin one way, drawn from the right: as drawn, its short side made 5 mm.
    let (a, b) = (on_page(&h, [180.0, 150.0]), on_page(&h, [30.0, 152.0]));
    drag(&mut h, a, b);
    let at = layout(&h).blocks.last().unwrap().at;
    assert!(close_mm(at, [30.0, 150.0, 150.0, 5.0]), "{at:?}");
    // The group's others in its flyout: chosen there, the slot shows it; nothing added until drawn.
    h.get_by_role_and_label(Role::Button, "Thermal image block tool").click_secondary();
    h.run_steps(2);
    h.get_by_role_and_label(Role::MenuItemRadio, "Photo").click();
    h.run_steps(2);
    assert_eq!(layout(&h).blocks.len(), n + 6);
    assert!(h.query_by_role_and_label(Role::Button, "Thermal image block tool").is_none());
    assert_eq!(h.state().report_tool(), Some(Kind::Photo));
    let (a, b) = (on_page(&h, [10.0, 10.0]), on_page(&h, [70.0, 55.0]));
    drag(&mut h, a, b);
    assert_eq!(layout(&h).blocks.last().unwrap().kind, Kind::Photo);
    // Drawn over a block, it draws: the block under it isn't moved.
    let before = layout(&h).blocks.clone();
    let (a, b) = (on_page(&h, [20.0, 20.0]), on_page(&h, [50.0, 45.0]));
    drag(&mut h, a, b);
    assert_eq!(layout(&h).blocks.len(), before.len() + 1);
    assert_eq!(layout(&h).blocks[..before.len()].iter().map(|b| b.at).collect::<Vec<_>>(), before.iter().map(|b| b.at).collect::<Vec<_>>());
    // Esc: back to Select, where a drag moves the block under it.
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().report_tool(), None);
    let count = layout(&h).blocks.len();
    let moved = layout(&h).blocks.last().unwrap().at;
    let (a, b) = (on_page(&h, [moved[0] + 5.0, moved[1] + 5.0]), on_page(&h, [moved[0] + 15.0, moved[1] + 25.0]));
    drag(&mut h, a, b);
    assert_eq!(layout(&h).blocks.len(), count);
    let now = layout(&h).blocks.last().unwrap().at;
    assert!(close_mm(now, [moved[0] + 10.0, moved[1] + 20.0, moved[2], moved[3]]), "{moved:?} → {now:?}");
    // The last group: the file's source; Select by its button.
    h.get_by_role_and_label(Role::Button, "Parameters block tool").click_secondary();
    h.run_steps(2);
    h.get_by_role_and_label(Role::MenuItemRadio, "Source").click();
    h.run_steps(2);
    assert_eq!(h.state().report_tool(), Some(Kind::Provenance));
    h.get_by_role_and_label(Role::Button, "Select tool").click();
    h.run_steps(2);
    assert_eq!(h.state().report_tool(), None);
    // The thermal image's tab: its tools again.
    h.get_by_role_and_label(Role::Tab, "Thermal image").click();
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::Button, "Spot tool").is_some());
    assert!(h.query_by_role_and_label(Role::Button, "Title block tool").is_none());
}

#[test]
fn a_block_slot_held_still_opens_its_flyout_and_chooses_nothing() {
    use planck_engine::report::Kind;
    let mut h = report_harness(&testfile("flir_c2.jpg"));
    // Held still well past a click (egui counts that as a drag): the flyout opens and stays, no tool is chosen.
    let slot = h.get_by_role_and_label(Role::Button, "Thermal image block tool").rect().center();
    h.hover_at(slot);
    h.run_steps(1);
    h.drag_at(slot);
    h.run_steps(6);
    assert!(h.query_by_role_and_label(Role::MenuItemRadio, "Photo").is_some());
    h.drop_at(slot);
    h.run_steps(2);
    assert_eq!(h.state().report_tool(), None);
    h.get_by_role_and_label(Role::MenuItemRadio, "Photo").click();
    h.run_steps(2);
    assert_eq!(h.state().report_tool(), Some(Kind::Photo));
}

#[test]
fn a_block_moved_by_a_finger_the_system_takes_back_stays_where_it_was() {
    let dir = temp_dir("move-cancel");
    let file = dir.join("a.jpg");
    std::fs::rename(radiometric(&dir), &file).unwrap();
    let mut h = report_harness(&file);
    let modifiers = egui::Modifiers::NONE;
    let finger = |id: u64, phase, pos| egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(id), phase, pos, force: None };
    let original = layout(&h);
    let before = original.blocks.first().unwrap().at;
    let a = on_page(&h, [before[0] + 5.0, before[1] + 5.0]);
    let b = on_page(&h, [before[0] + 15.0, before[1] + 25.0]);
    // A finger presses on the first block (the title) and moves it (Select), and is let go.
    let press = |h: &mut Harness<'_, App>, id: u64, from: egui::Pos2, to: egui::Pos2| {
        h.hover_at(from);
        h.run_steps(1);
        h.input_mut().events.extend([
            finger(id, egui::TouchPhase::Start, from),
            egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers },
        ]);
        h.step();
        for i in 1..=4 {
            h.hover_at(from + (to - from) * (i as f32 / 4.0));
            h.run_steps(1);
        }
    };
    let release = |h: &mut Harness<'_, App>, id: u64, at: egui::Pos2| {
        h.input_mut().events.extend([
            finger(id, egui::TouchPhase::End, at),
            egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers },
        ]);
        h.step();
        h.run_steps(2);
    };
    let moved = [before[0] + 10.0, before[1] + 20.0, before[2], before[3]];
    press(&mut h, 1, a, b);
    // Another finger (a palm) taken back: still moving, the keys wait.
    h.input_mut().events.extend([finger(2, egui::TouchPhase::Start, b), finger(2, egui::TouchPhase::Cancel, b)]);
    h.step();
    h.run_steps(1);
    h.key_press(Key::L);
    h.run_steps(2);
    assert!(h.query_by_label("Report page").is_some(), "another finger's cancel let go of the move");
    // The moving finger taken back: the block stays where it was, a tool's letter works again.
    h.input_mut().events.extend([finger(1, egui::TouchPhase::Cancel, b), egui::Event::PointerGone]);
    h.step();
    h.run_steps(2);
    assert_eq!(layout(&h).blocks.first().unwrap().at, before);
    h.key_press(Key::L);
    h.run_steps(2);
    assert!(h.query_by_label("Report page").is_none(), "the keys still wait after the move's finger was taken back");
    // The next finger moves it, no release in between. (Put back: moved, it lies under the block below.)
    h.state_mut().command("ui.report", &json!({ "on": true })).unwrap();
    h.run_steps(3);
    press(&mut h, 3, a, b);
    release(&mut h, 3, b);
    let now = layout(&h).blocks.first().unwrap().at;
    assert!(close_mm(now, moved), "the next finger didn't move it: {before:?} → {now:?}");
    h.state_mut().command("report.set", &json!({ "layout": original.to_json() })).unwrap();
    h.run_steps(2);
    // Taken back in the very frame the move would begin: nothing moves, the keys work.
    h.hover_at(a);
    h.run_steps(1);
    h.input_mut().events.extend([
        finger(1, egui::TouchPhase::Start, a),
        egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers },
    ]);
    h.step();
    h.input_mut().events.extend([egui::Event::PointerMoved(b), finger(1, egui::TouchPhase::Cancel, b), egui::Event::PointerGone]);
    h.step();
    h.run_steps(1);
    h.key_press(Key::L);
    h.run_steps(2);
    assert!(h.query_by_label("Report page").is_none(), "a move begun in its finger's cancelling frame stayed");
    h.state_mut().command("ui.report", &json!({ "on": true })).unwrap();
    h.run_steps(3);
    let now = layout(&h).blocks.first().unwrap().at;
    assert!(close_mm(now, before), "{before:?} → {now:?}");
    // And the next finger moves it, no release in between.
    press(&mut h, 1, a, b);
    release(&mut h, 1, b);
    let now = layout(&h).blocks.first().unwrap().at;
    assert!(close_mm(now, moved), "{before:?} → {now:?}");
    h.state_mut().command("report.set", &json!({ "layout": original.to_json() })).unwrap();
    h.run_steps(2);
    // Taken back while moving it, and another finger pressing on it in that same frame: that finger moves it.
    press(&mut h, 1, a, b);
    h.input_mut().events.extend([
        finger(1, egui::TouchPhase::Cancel, b),
        egui::Event::PointerGone,
        finger(5, egui::TouchPhase::Start, a),
        egui::Event::PointerMoved(a),
        egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers },
    ]);
    h.step();
    for i in 1..=4 {
        h.hover_at(a + (b - a) * (i as f32 / 4.0));
        h.run_steps(1);
    }
    release(&mut h, 5, b);
    let now = layout(&h).blocks.first().unwrap().at;
    assert!(close_mm(now, moved), "a finger pressing in another's cancelling frame didn't move it: {before:?} → {now:?}");
    h.state_mut().command("report.set", &json!({ "layout": original.to_json() })).unwrap();
    h.run_steps(2);
    // The same in the browser's order (the press before its finger's start, no `PointerGone`): that finger moves it.
    press(&mut h, 1, a, b);
    h.input_mut().events.extend([
        finger(1, egui::TouchPhase::Cancel, b),
        egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers },
        finger(9, egui::TouchPhase::Start, a),
    ]);
    h.step();
    for i in 1..=4 {
        h.hover_at(a + (b - a) * (i as f32 / 4.0));
        h.run_steps(1);
    }
    release(&mut h, 9, b);
    let now = layout(&h).blocks.first().unwrap().at;
    assert!(close_mm(now, moved), "in the browser's order: {before:?} → {now:?}");
    h.state_mut().command("report.set", &json!({ "layout": original.to_json() })).unwrap();
    h.run_steps(2);
    // In the browser, taken back before egui called it a drag (no `PointerGone`, the button still down to egui):
    // a mouse moving on afterwards moves nothing.
    h.hover_at(a);
    h.run_steps(1);
    h.input_mut().events.extend([
        egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers },
        finger(10, egui::TouchPhase::Start, a),
    ]);
    h.step();
    h.input_mut().events.push(finger(10, egui::TouchPhase::Cancel, a));
    h.step();
    for i in 1..=4 {
        h.hover_at(a + (b - a) * (i as f32 / 4.0));
        h.run_steps(1);
    }
    h.input_mut().events.push(egui::Event::PointerButton { pos: b, button: egui::PointerButton::Primary, pressed: false, modifiers });
    h.step();
    h.run_steps(2);
    assert_eq!(layout(&h).blocks, original.blocks, "a block moved with no finger or button holding it");
    // In the browser, a finger on a field beside the page (the resolution) taken back, and another pressing the block in that same
    // frame: that finger moves the block, not the field.
    let width = h.get_by_label("Resolution").rect().center();
    h.hover_at(width);
    h.run_steps(1);
    h.input_mut().events.extend([
        egui::Event::PointerButton { pos: width, button: egui::PointerButton::Primary, pressed: true, modifiers },
        finger(11, egui::TouchPhase::Start, width),
    ]);
    h.step();
    h.input_mut().events.extend([
        finger(11, egui::TouchPhase::Cancel, width),
        egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers },
        finger(12, egui::TouchPhase::Start, a),
    ]);
    h.step();
    for i in 1..=4 {
        h.hover_at(a + (b - a) * (i as f32 / 4.0));
        h.run_steps(1);
    }
    release(&mut h, 12, b);
    assert_eq!(layout(&h).dpi, original.dpi, "the resolution moved");
    let now = layout(&h).blocks.first().unwrap().at;
    assert!(close_mm(now, moved), "after a field's press taken back: {before:?} → {now:?}");
    h.state_mut().command("report.set", &json!({ "layout": original.to_json() })).unwrap();
    h.run_steps(2);
    // The same with a tap on the page, pressed and let go in that frame: egui drags nothing afterwards.
    h.hover_at(width);
    h.run_steps(1);
    h.input_mut().events.extend([
        egui::Event::PointerButton { pos: width, button: egui::PointerButton::Primary, pressed: true, modifiers },
        finger(13, egui::TouchPhase::Start, width),
    ]);
    h.step();
    h.input_mut().events.extend([
        finger(13, egui::TouchPhase::Cancel, width),
        egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers },
        finger(14, egui::TouchPhase::Start, a),
        egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: false, modifiers },
        finger(14, egui::TouchPhase::End, a),
    ]);
    h.step();
    assert_eq!(h.ctx.dragged_id(), None, "a tap in a finger's cancelling frame left the page dragged");
    h.run_steps(2);
    assert_eq!(layout(&h).blocks, original.blocks);
    // Taken back while moving it, and another finger pressing off the page in that same frame: egui lets go of the
    // page (that press isn't a move).
    let off = h.get_by_label("Report page").rect().left_top() - egui::vec2(20.0, -40.0);
    press(&mut h, 1, a, b);
    h.input_mut().events.extend([
        finger(1, egui::TouchPhase::Cancel, b),
        egui::Event::PointerGone,
        finger(8, egui::TouchPhase::Start, off),
        egui::Event::PointerMoved(off),
        egui::Event::PointerButton { pos: off, button: egui::PointerButton::Primary, pressed: true, modifiers },
    ]);
    h.step();
    assert_eq!(h.ctx.dragged_id(), None, "a press off the page kept egui dragging it");
    release(&mut h, 8, off);
    assert_eq!(layout(&h).blocks, original.blocks);
    // A drag on bare paper taken back: the next finger moves a block, no release in between.
    let (pw, ph) = original.size_mm();
    let bare = (0..20)
        .flat_map(|i| (0..20).map(move |j| [pw * (i as f32 + 0.5) / 20.0, ph * (j as f32 + 0.5) / 20.0]))
        .find(|&[x, y]| {
            original
                .blocks
                .iter()
                .all(|b| !(x >= b.at[0] - 2.0 && x <= b.at[0] + b.at[2] + 2.0 && y >= b.at[1] - 2.0 && y <= b.at[1] + b.at[3] + 2.0))
        })
        .expect("bare paper");
    let bare = on_page(&h, bare);
    press(&mut h, 6, bare, bare + egui::vec2(40.0, 40.0));
    h.input_mut().events.extend([finger(6, egui::TouchPhase::Cancel, bare + egui::vec2(40.0, 40.0)), egui::Event::PointerGone]);
    h.step();
    h.run_steps(2);
    assert_eq!(layout(&h).blocks, original.blocks);
    press(&mut h, 7, a, b);
    release(&mut h, 7, b);
    let now = layout(&h).blocks.first().unwrap().at;
    assert!(close_mm(now, moved), "after a drag on bare paper taken back: {before:?} → {now:?}");
    // The Report tab hidden: a finger taken back on the thermal image, and another pressing where the page was, in
    // that same frame. egui's drag stays with what is shown.
    let (p, q) = (on_page(&h, [60.0, 120.0]), on_page(&h, [80.0, 140.0]));
    h.state_mut().command("ui.report", &json!({ "on": false })).unwrap();
    h.run_steps(3);
    assert!(h.query_by_label("Report page").is_none());
    h.hover_at(p);
    h.run_steps(1);
    h.input_mut().events.extend([
        egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: true, modifiers },
        finger(20, egui::TouchPhase::Start, p),
    ]);
    h.step();
    h.input_mut().events.extend([
        finger(20, egui::TouchPhase::Cancel, p),
        egui::Event::PointerButton { pos: q, button: egui::PointerButton::Primary, pressed: true, modifiers },
        finger(21, egui::TouchPhase::Start, q),
    ]);
    h.step();
    h.hover_at(q + egui::vec2(30.0, 30.0));
    h.run_steps(1);
    let dragged = h.ctx.dragged_id();
    assert!(dragged.is_none_or(|d| h.ctx.read_response(d).is_some()), "the hidden page took egui's drag");
    release(&mut h, 21, q + egui::vec2(30.0, 30.0));
}

#[test]
fn a_block_tool_draws_with_the_primary_button_alone_on_the_paper_it_began_on_and_keeps_its_slot() {
    use planck_engine::report::{Kind, Orientation, Paper};
    let dir = temp_dir("sketch-more");
    let file = dir.join("a.jpg");
    std::fs::rename(radiometric(&dir), &file).unwrap();
    let mut h = report_harness(&file);
    h.get_by_role_and_label(Role::Button, "Thermal image block tool").click();
    h.run_steps(2);
    let n = layout(&h).blocks.len();
    // Another button pressed and let go meanwhile: still drawing, the block drawn when the first is let go.
    let (a, b, c) = (on_page(&h, [20.0, 30.0]), on_page(&h, [60.0, 60.0]), on_page(&h, [90.0, 80.0]));
    press_and_move(&mut h, a, b);
    let modifiers = egui::Modifiers::NONE;
    for pressed in [true, false] {
        h.input_mut().events.push(egui::Event::PointerButton { pos: b, button: egui::PointerButton::Secondary, pressed, modifiers });
        h.run_steps(1);
    }
    assert_eq!(layout(&h).blocks.len(), n);
    for i in 1..=4 {
        h.hover_at(b + (c - b) * (i as f32 / 4.0));
        h.run_steps(1);
    }
    h.drop_at(c);
    h.run_steps(2);
    assert_eq!(layout(&h).blocks.len(), n + 1);
    let at = layout(&h).blocks.last().unwrap().at;
    assert!(close_mm(at, [20.0, 30.0, 70.0, 50.0]), "{at:?}");
    // The paper turned while drawing: let go of, nothing added.
    press_and_move(&mut h, a, b);
    let mut l = layout(&h);
    (l.orientation, l.blocks) = (Orientation::Landscape, Vec::new());
    h.state_mut().command("report.set", &json!({ "layout": l.to_json() })).unwrap();
    h.run_steps(2);
    h.drop_at(b);
    h.run_steps(2);
    assert!(layout(&h).blocks.is_empty());
    // Added from *Add a block…* while a tool of its group is chosen: the slot keeps showing the tool.
    h.get_by_role_and_label(Role::Button, "Title block tool").click();
    h.run_steps(2);
    h.get_by_label("Add a block").click();
    h.run_steps(2);
    h.get_by_label("Notes").click();
    h.run_steps(3);
    assert_eq!(layout(&h).blocks.last().unwrap().kind, Kind::Notes);
    assert!(
        h.query_by_role_and_label(Role::Button, "Title block tool")
            .is_some_and(|n| n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True))
    );
    // Back to Select, the slot shows the kind last added.
    h.get_by_role_and_label(Role::Button, "Select tool").click();
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::Button, "Notes block tool").is_some());
    h.get_by_role_and_label(Role::Button, "Thermal image block tool").click();
    h.run_steps(2);
    // Pressed and let go in one frame (a quick tap): placed at its usual size there.
    let count = layout(&h).blocks.len();
    let tap = on_page(&h, [30.0, 100.0]);
    h.hover_at(tap);
    h.run_steps(1);
    h.input_mut().events.extend([
        egui::Event::PointerButton { pos: tap, button: egui::PointerButton::Primary, pressed: true, modifiers },
        egui::Event::PointerButton { pos: tap, button: egui::PointerButton::Primary, pressed: false, modifiers },
    ]);
    h.step();
    h.run_steps(2);
    assert_eq!(layout(&h).blocks.len(), count + 1);
    let at = layout(&h).blocks.last().unwrap().at;
    assert!((at[0] - 30.0).abs() <= 0.6 && (at[1] - 100.0).abs() <= 0.6, "{at:?}");
    // On a page shown small, a drag within a click's few points still draws, by its millimetres.
    let mut l = layout(&h);
    (l.paper, l.orientation) = (Paper::Custom { width: 1000.0, height: 1000.0 }, Orientation::Portrait);
    (l.blocks, l.dpi) = (Vec::new(), 100);
    h.state_mut().command("report.set", &json!({ "layout": l.to_json() })).unwrap();
    h.run_steps(3);
    let page = h.get_by_label("Report page").rect();
    let per_mm = page.width() / layout(&h).size_mm().0;
    // (Small enough that 4 points, within a click's distance, are over 5 mm.)
    assert!(4.0 / per_mm >= 5.0, "{per_mm}");
    let from = on_page(&h, [100.0, 100.0]);
    let to = from + egui::vec2(4.0, 0.0);
    h.hover_at(from);
    h.run_steps(1);
    h.drag_at(from);
    h.run_steps(1);
    h.hover_at(to);
    h.run_steps(1);
    h.drop_at(to);
    h.run_steps(2);
    let at = layout(&h).blocks.last().unwrap().at;
    assert!(close_mm(at, [100.0, 100.0, (4.0 / per_mm / 0.5).round() * 0.5, 5.0]), "{at:?} at {per_mm} pt/mm");
    // The same, pressed, moved and let go within one frame.
    let from = on_page(&h, [100.0, 300.0]);
    let to = from + egui::vec2(4.0, 0.0);
    h.hover_at(from);
    h.run_steps(1);
    h.input_mut().events.extend([
        egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers },
        egui::Event::PointerMoved(to),
        egui::Event::PointerButton { pos: to, button: egui::PointerButton::Primary, pressed: false, modifiers },
    ]);
    h.step();
    h.run_steps(2);
    let at = layout(&h).blocks.last().unwrap().at;
    assert!(close_mm(at, [100.0, 300.0, (4.0 / per_mm / 0.5).round() * 0.5, 5.0]), "{at:?} at {per_mm} pt/mm");
    // Let go and pressed again elsewhere in one frame: the first drawn to where it was let go, the new press draws.
    let count = layout(&h).blocks.len();
    let (a, b) = (on_page(&h, [100.0, 500.0]), on_page(&h, [200.0, 600.0]));
    let (b2, c) = (on_page(&h, [250.0, 650.0]), on_page(&h, [350.0, 750.0]));
    press_and_move(&mut h, a, b);
    h.input_mut().events.extend([
        egui::Event::PointerButton { pos: b, button: egui::PointerButton::Primary, pressed: false, modifiers },
        egui::Event::PointerMoved(b2),
        egui::Event::PointerButton { pos: b2, button: egui::PointerButton::Primary, pressed: true, modifiers },
    ]);
    h.step();
    h.run_steps(1);
    assert_eq!(layout(&h).blocks.len(), count + 1);
    let at = layout(&h).blocks.last().unwrap().at;
    assert!(close_mm(at, [100.0, 500.0, 100.0, 100.0]), "{at:?}");
    for i in 1..=4 {
        h.hover_at(b2 + (c - b2) * (i as f32 / 4.0));
        h.run_steps(1);
    }
    h.drop_at(c);
    h.run_steps(2);
    assert_eq!(layout(&h).blocks.len(), count + 2);
    let at = layout(&h).blocks.last().unwrap().at;
    assert!(close_mm(at, [250.0, 650.0, 100.0, 100.0]), "{at:?}");
    // A touch taken back by the system (no release follows): the drawing goes, a tool's letter works again;
    // another finger's (a palm) doesn't count.
    let modifiers = egui::Modifiers::NONE;
    let finger = |id: u64, phase, pos| egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(id), phase, pos, force: None };
    h.hover_at(a);
    h.run_steps(1);
    h.input_mut().events.extend([
        finger(1, egui::TouchPhase::Start, a),
        egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers },
    ]);
    h.step();
    for i in 1..=4 {
        h.hover_at(a + (b - a) * (i as f32 / 4.0));
        h.run_steps(1);
    }
    h.input_mut().events.extend([finger(2, egui::TouchPhase::Start, c), finger(2, egui::TouchPhase::Cancel, c)]);
    h.step();
    h.run_steps(1);
    h.key_press(Key::L);
    h.run_steps(2);
    assert!(h.query_by_label("Report page").is_some(), "another finger's cancel let go of the drawing");
    h.input_mut().events.extend([finger(1, egui::TouchPhase::Cancel, b), egui::Event::PointerGone]);
    h.step();
    h.run_steps(1);
    h.key_press(Key::L);
    h.run_steps(2);
    assert!(h.query_by_label("Report page").is_none());
    h.drop_at(b);
    h.run_steps(2);
    assert_eq!(layout(&h).blocks.len(), count + 2);
    h.state_mut().command("ui.report", &json!({ "on": true })).unwrap();
    h.run_steps(3);
    // A finger taken back, and in that same frame another tapping: the tap places its block, the drawing goes.
    h.hover_at(a);
    h.run_steps(1);
    h.input_mut().events.extend([
        finger(1, egui::TouchPhase::Start, a),
        egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers },
    ]);
    h.step();
    h.input_mut().events.extend([
        finger(1, egui::TouchPhase::Cancel, a),
        egui::Event::PointerGone,
        finger(3, egui::TouchPhase::Start, c),
        egui::Event::PointerMoved(c),
        egui::Event::PointerButton { pos: c, button: egui::PointerButton::Primary, pressed: true, modifiers },
        finger(3, egui::TouchPhase::End, c),
        egui::Event::PointerButton { pos: c, button: egui::PointerButton::Primary, pressed: false, modifiers },
    ]);
    h.step();
    h.run_steps(2);
    assert_eq!(layout(&h).blocks.len(), count + 3, "a new finger's tap in another's cancelling frame placed nothing");
    // Taken back, and the next finger pressing and taken back too, all in one frame (the browser's order): nothing.
    h.hover_at(a);
    h.run_steps(1);
    h.input_mut().events.extend([
        egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers },
        finger(1, egui::TouchPhase::Start, a),
    ]);
    h.step();
    h.input_mut().events.extend([
        finger(1, egui::TouchPhase::Cancel, a),
        egui::Event::PointerButton { pos: c, button: egui::PointerButton::Primary, pressed: true, modifiers },
        finger(3, egui::TouchPhase::Start, c),
        finger(3, egui::TouchPhase::Cancel, c),
    ]);
    h.step();
    h.run_steps(2);
    h.input_mut().events.push(egui::Event::PointerButton { pos: c, button: egui::PointerButton::Primary, pressed: false, modifiers });
    h.step();
    h.run_steps(2);
    assert_eq!(layout(&h).blocks.len(), count + 3, "a press whose finger was taken back in the same frame drew");
    // A mouse click after the cancel, in that same frame: it places its block too.
    h.hover_at(a);
    h.run_steps(1);
    h.input_mut().events.extend([
        finger(1, egui::TouchPhase::Start, a),
        egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers },
    ]);
    h.step();
    h.input_mut().events.extend([
        finger(1, egui::TouchPhase::Cancel, a),
        egui::Event::PointerGone,
        egui::Event::PointerMoved(c),
        egui::Event::PointerButton { pos: c, button: egui::PointerButton::Primary, pressed: true, modifiers },
        egui::Event::PointerButton { pos: c, button: egui::PointerButton::Primary, pressed: false, modifiers },
    ]);
    h.step();
    h.run_steps(2);
    assert_eq!(layout(&h).blocks.len(), count + 4, "a mouse click in a finger's cancelling frame placed nothing");
    // A tap closing a slot's list, pressed and let go in one frame: it closes the list, nothing added.
    h.get_by_role_and_label(Role::Button, "Thermal image block tool").click_secondary();
    h.run_steps(3);
    assert!(egui::Popup::is_any_open(&h.ctx));
    let tap = on_page(&h, [400.0, 400.0]);
    h.input_mut().events.extend([
        egui::Event::PointerMoved(tap),
        egui::Event::PointerButton { pos: tap, button: egui::PointerButton::Primary, pressed: true, modifiers },
        egui::Event::PointerButton { pos: tap, button: egui::PointerButton::Primary, pressed: false, modifiers },
    ]);
    h.step();
    h.run_steps(2);
    assert!(!egui::Popup::is_any_open(&h.ctx));
    assert_eq!(layout(&h).blocks.len(), count + 4);
    // Pressed off the page, moved onto it and let go, in one frame: nothing drawn.
    let page = h.get_by_label("Report page").rect();
    let (off, on) = (page.left_top() - egui::vec2(20.0, -40.0), on_page(&h, [100.0, 100.0]));
    h.hover_at(off);
    h.run_steps(1);
    h.input_mut().events.extend([
        egui::Event::PointerButton { pos: off, button: egui::PointerButton::Primary, pressed: true, modifiers },
        egui::Event::PointerMoved(on),
        egui::Event::PointerButton { pos: on, button: egui::PointerButton::Primary, pressed: false, modifiers },
    ]);
    h.step();
    h.run_steps(2);
    assert_eq!(layout(&h).blocks.len(), count + 4);
}

#[test]
fn a_block_being_drawn_goes_with_esc_or_another_file_and_a_tool_letter_waits() {
    use planck_engine::report::Kind;
    let dir = temp_dir("sketch");
    let made = radiometric(&dir);
    std::fs::rename(&made, dir.join("a.jpg")).unwrap();
    std::fs::copy(dir.join("a.jpg"), dir.join("b.jpg")).unwrap();
    let mut h = report_harness(&dir.join("a.jpg"));
    h.get_by_role_and_label(Role::Button, "Thermal image block tool").click();
    h.run_steps(2);
    let n = layout(&h).blocks.len();
    let (a, b) = (on_page(&h, [20.0, 30.0]), on_page(&h, [90.0, 80.0]));
    // Esc while drawing: nothing added, the tool stays (a second Esc is for it).
    press_and_move(&mut h, a, b);
    h.key_press(Key::Escape);
    h.run_steps(1);
    // (Moved on after it, the same press draws nothing again.)
    for d in [10.0, 20.0, 30.0] {
        h.hover_at(b + egui::vec2(d, d));
        h.run_steps(1);
    }
    h.drop_at(b);
    h.run_steps(2);
    assert_eq!(layout(&h).blocks.len(), n);
    assert_eq!(h.state().report_tool(), Some(Kind::Thermal));
    // With a field being typed in (a drag leaves it its focus): the first Esc lets the block go.
    h.get_by_label("Report notes").focus();
    h.run_steps(2);
    press_and_move(&mut h, a, b);
    h.key_press(Key::Escape);
    h.run_steps(1);
    h.drop_at(b);
    h.run_steps(2);
    assert_eq!(layout(&h).blocks.len(), n);
    // A tool's letter while drawing does nothing: the block is drawn.
    press_and_move(&mut h, a, b);
    h.key_press(Key::L);
    h.run_steps(1);
    assert!(h.query_by_label("Report page").is_some());
    h.drop_at(b);
    h.run_steps(2);
    assert_eq!(layout(&h).blocks.len(), n + 1);
    // Another file opened while drawing (as a folder search's): nothing added to its page.
    // (Saved first, so nothing asks, and the button stays down.)
    h.state_mut().command("analysis.save", &serde_json::Value::Null).unwrap();
    press_and_move(&mut h, a, b);
    h.state_mut().command("file.open", &json!({ "path": dir.join("b.jpg") })).unwrap();
    h.run_steps(3);
    assert_eq!(h.state().session().doc().unwrap().path.file_name().unwrap(), "b.jpg");
    let other = layout(&h).blocks.len();
    for d in [10.0, 20.0, 30.0] {
        h.hover_at(b + egui::vec2(d, d));
        h.run_steps(1);
    }
    h.drop_at(b);
    h.run_steps(2);
    assert_eq!(layout(&h).blocks.len(), other);
    // The next drag draws on b.jpg's page.
    drag(&mut h, a, b);
    assert_eq!(layout(&h).blocks.len(), other + 1);
    // A finger lifted (the pointer gone in the frame it is let go): drawn to where it lifted.
    let (c, near, d) = (on_page(&h, [10.0, 150.0]), on_page(&h, [50.0, 180.0]), on_page(&h, [60.0, 190.0]));
    press_and_move(&mut h, c, near);
    let modifiers = egui::Modifiers::NONE;
    h.input_mut().events.extend([
        egui::Event::PointerMoved(d),
        egui::Event::PointerButton { pos: d, button: egui::PointerButton::Primary, pressed: false, modifiers },
        egui::Event::PointerGone,
    ]);
    h.run_steps(2);
    let at = layout(&h).blocks.last().unwrap().at;
    assert!(close_mm(at, [10.0, 150.0, 50.0, 40.0]), "{at:?}");
    // On US Letter (not a multiple of the 0.5 mm grid): drawn into the corner, it stays on the page.
    h.state_mut().command("analysis.save", &serde_json::Value::Null).unwrap();
    let mut l = layout(&h);
    l.paper = planck_engine::report::Paper::Letter;
    l.blocks.clear();
    h.state_mut().command("report.set", &json!({ "layout": l.to_json() })).unwrap();
    h.run_steps(3);
    let (pw, ph) = layout(&h).size_mm();
    let page = h.get_by_label("Report page").rect();
    let a = on_page(&h, [pw - 50.0, ph - 50.0]);
    drag(&mut h, a, page.max + egui::vec2(20.0, 20.0));
    assert_eq!(layout(&h).blocks.len(), 1, "{}", h.state().session().status);
    let at = layout(&h).blocks.last().unwrap().at;
    assert!(at[0] + at[2] <= pw + 1e-3 && at[1] + at[3] <= ph + 1e-3, "{at:?} on {pw} × {ph}");
    // A tool's letter on the Report tab, nothing drawn: the thermal image, with the tool.
    h.key_press(Key::L);
    h.run_steps(2);
    assert!(h.query_by_label("Report page").is_none(), "{}", h.state().session().status);
    assert!(h.query_by_role_and_label(Role::Button, "Line tool").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_sensor_log_gives_the_file_its_climate_from_the_climate_card() {
    // In a browser, where the page's picker hands the log over; the desktop's file dialog leads to the same window.
    let mut h = harness(Start { browser: true, ..Start::default() });
    let bytes = std::fs::read(testfile("flir_c2.jpg")).unwrap();
    let captured = planck_thermogram::Thermogram::from_bytes(&bytes).unwrap().metadata.captured.unwrap().timestamp();
    h.state_mut().open_files(vec![("flir_c2.jpg".to_owned(), bytes)]);
    settle(&mut h);
    for card in ["image", "histogram", "measurements", "parameters"] {
        h.state_mut().command("ui.card", &json!({ "card": card, "on": false })).unwrap();
    }
    h.run_steps(2);
    h.get_by_label("Climate").click();
    h.run_steps(3);
    h.get_by_label("Load sensor log…").click();
    h.run_steps(2);
    assert!(h.state_mut().take_sensor_log_request());
    assert!(!h.state_mut().take_sensor_log_request(), "asked once");
    // Seconds since 1970; the time last, the humidity before the temperature, and a fourth column no header names as
    // the outside air: guessed from the header's words, the outside air left out.
    let log = format!("Feuchte %;Temp °C;Taupunkt;Zeit\n40;21;7;{}\n60;23;15;{}\n", captured - 600, captured + 600);
    assert!(h.state_mut().sensor_log_picked("first.csv", log.clone().into_bytes()));
    h.run_steps(3);
    assert!(h.state().session().sensor_log_info().is_none(), "nothing loaded before Load");
    h.get_by_label("Load the sensor log").click();
    h.run_steps(3);
    let first = h.state().session().building().unwrap();
    assert!(first.climate.air_c > 21.0 && first.climate.air_c < 23.0 && first.climate.humidity_pct > 40.0, "{first:?}");
    assert_eq!(first.outside_c, None, "no header names the outside air");
    // Another log in its place, its columns chosen by hand: the third as the outside air.
    h.get_by_label("Load another sensor log").click();
    h.run_steps(2);
    assert!(h.state_mut().take_sensor_log_request());
    let log = log.replacen("Feuchte %;Temp °C;Taupunkt", "rh;air;out", 1).replace(";7;", ";2;").replace(";15;", ";4;");
    assert!(h.state_mut().sensor_log_picked("logger.csv", log.into_bytes()));
    h.run_steps(3);
    for (field, choice) in [("Column of the inside air", "2: air"), ("Column of the humidity", "1: rh"), ("Column of the outside air", "3: out")] {
        h.get_by_label(field).click();
        h.run_steps(2);
        h.get_by_label(choice).click();
        h.run_steps(2);
    }
    h.state_mut().command("climate.clear", &json!(null)).unwrap();
    h.run_steps(2);
    h.get_by_label("Load the sensor log").click();
    h.run_steps(3);
    let s = h.state().session();
    assert!(s.status.contains("Sensor log logger.csv"), "{}", s.status);
    // About halfway between the readings (the capture time has milliseconds too): about halfway between their values.
    let c = s.building().unwrap();
    let near = |v: f64, mid: f64, step: f64| (v - mid).abs() <= step * 0.01;
    assert!(near(c.climate.air_c, 22.0, 2.0) && near(c.climate.humidity_pct, 50.0, 20.0) && near(c.outside_c.unwrap(), 3.0, 2.0), "{c:?}");
    assert_eq!(s.climate_from(), Some("the sensor log logger.csv"));
    h.get_by_label("From the sensor log logger.csv");
    // Given by hand, then taken from the log again.
    h.state_mut().command("climate.set", &json!({ "air": 18, "humidity": 45 })).unwrap();
    h.run_steps(3);
    h.get_by_label("Given by hand");
    h.get_by_label("Take the climate from the sensor log").click();
    h.run_steps(3);
    assert_eq!(h.state().session().building().unwrap(), c);
    h.get_by_label("Remove the sensor log").click();
    h.run_steps(3);
    assert!(h.state().session().sensor_log_info().is_none() && h.state().session().climate().is_some());
    h.get_by_label("Load sensor log…");
}

/// Four frames of one scene, 20° apart (30° across), as TIFFs written to `dir`.
fn panorama_frames(dir: &Path) -> Vec<PathBuf> {
    let scene = fixture::Scene::new(21);
    (0..4)
        .map(|k| {
            let path = dir.join(format!("frame{k}.tif"));
            let mut t = scene.frame(96, 72, 30.0, &fixture::ypr(20.0 * f64::from(k), 0.5 * f64::from(k), 0.0));
            t.metadata.field_of_view_deg = None;
            planck_thermogram::plain::write_tiff(&t, &path).unwrap();
            path
        })
        .collect()
}

fn disabled(h: &Harness<'_, App>, label: &str) -> bool {
    h.get_by_role_and_label(Role::Button, label).accesskit_node().is_disabled()
}

#[test]
fn the_panorama_window_picks_frames_among_the_folder_and_shows_what_stitching_found() {
    let dir = temp_dir("panorama");
    let frames = panorama_frames(&dir);
    let mut h = harness(Start { file: Some(frames[0].clone()), ..Start::default() });
    settle(&mut h);
    h.get_by_role_and_label(Role::Tab, "Export").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Panorama…").click();
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::CheckBox, "frame3.tif").is_some(), "the folder's files are listed");
    // Fewer than two frames picked: not stitched, and said why.
    assert!(disabled(&h, "Stitch the frames picked into a panorama"));
    assert!(disabled(&h, "Stop stitching"));
    h.get_by_label("Pick every file as a frame").click();
    h.run_steps(2);
    assert!(!disabled(&h, "Stitch the frames picked into a panorama"));
    h.get_by_label("Pick no frame").click();
    h.run_steps(2);
    assert!(disabled(&h, "Stitch the frames picked into a panorama"));
    // Stitched (as the window's Stitch… does, after the system's dialog): Stop while it runs, then what it found.
    let out = dir.join("pano.tif");
    let paths: Vec<String> = frames.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    h.state_mut().command("stitch.run", &json!({ "paths": paths, "path": out, "fov": 30.0 })).unwrap();
    // Held running: Stop is offered, and another stitching isn't.
    h.state_mut().hold_background(true);
    h.get_by_label("Pick every file as a frame").click();
    h.run_steps(2);
    assert!(!disabled(&h, "Stop stitching"));
    assert!(disabled(&h, "Stitch the frames picked into a panorama"));
    assert!(h.query_by_label("Stitching…").is_some());
    h.state_mut().hold_background(false);
    settle(&mut h);
    assert!(h.state().session().status.starts_with("Stitched 4 of 4 frames into pano.tif"), "{}", h.state().session().status);
    assert!(h.query_by_label("4 of 4 frames placed").is_some());
    // The window's × (or `ui.stitch` again) closes it.
    h.state_mut().command("ui.stitch", &json!({ "on": false })).unwrap();
    h.run_steps(2);
    assert!(h.query_by_label("Pick no frame").is_none());
}

#[test]
fn a_panorama_shows_its_seams_and_the_frame_under_the_pointer() {
    let dir = temp_dir("panorama-seams");
    let frames = panorama_frames(&dir);
    let mut h = harness(Start { file: Some(frames[0].clone()), ..Start::default() });
    settle(&mut h);
    // Not a panorama: no seams to show (turning them off always works).
    assert!(h.state_mut().command("ui.seams", &json!({ "on": true })).unwrap_err().contains("panorama"));
    h.state_mut().command("ui.seams", &json!({ "on": false })).unwrap();
    assert!(h.query_by_label("Show where the panorama's frames meet").is_none());
    let out = dir.join("pano.tif");
    let paths: Vec<String> = frames.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    h.state_mut().command("stitch.run", &json!({ "paths": paths, "path": out, "fov": 30.0 })).unwrap();
    settle(&mut h);
    assert_eq!(h.state().session().doc().unwrap().path, out);
    h.run_steps(2);
    // The Image card's switch is the command's.
    let on = |h: &Harness<'_, App>| {
        h.get_by_label("Show where the panorama's frames meet").accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
    };
    assert!(!on(&h));
    h.get_by_label("Show where the panorama's frames meet").click();
    h.run_steps(2);
    assert!(on(&h), "the switch turned them on");
    h.state_mut().command("ui.seams", &json!({ "on": false })).unwrap();
    h.run_steps(2);
    assert!(!on(&h));
    h.state_mut().command("ui.seams", &json!({ "on": true })).unwrap();
    h.run_steps(2);
    // Over the picture, the reading names the frame the pixel came from.
    let t = h.state().session().doc().unwrap().t.clone();
    let mut named = Vec::new();
    for k in 1..12 {
        h.hover_at(egui::pos2(100.0 + 80.0 * k as f32, 400.0));
        h.run_steps(2);
        if let Some(r) = h.state().cursor_reading() {
            let (x, y) = r
                .split(" at ")
                .nth(1)
                .and_then(|p| {
                    let mut n = p.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse::<usize>().unwrap());
                    Some((n.next()?, n.next()?))
                })
                .unwrap();
            match t.panorama_frame_at(x, y) {
                Some(name) => {
                    assert!(r.ends_with(&format!(" · frame {name}")), "{r}");
                    named.push(name.to_owned());
                }
                None => assert!(!r.contains(" · frame "), "{r}"),
            }
        }
    }
    assert!(!named.is_empty(), "the pointer crossed the panorama");
    // A panorama saved before its frames were kept: the switch shown off, saying why.
    let old = dir.join("old.tif");
    let bare = planck_thermogram::Thermogram::new(t.width(), t.height(), t.celsius().to_vec(), planck_thermogram::SourceFormat::Tiff).unwrap();
    std::fs::write(&old, planck_thermogram::plain::panorama_tiff_bytes(&bare, t.panorama_record().unwrap()).unwrap()).unwrap();
    h.state_mut().command("file.open", &json!({ "path": old })).unwrap();
    settle(&mut h);
    h.run_steps(2);
    let node = h.get_by_label("Show where the panorama's frames meet");
    assert!(node.accesskit_node().is_disabled());
    assert!(h.state_mut().command("ui.seams", &json!({ "on": true })).unwrap_err().contains("stitch it again"));
}

#[test]
fn this_burst_picks_the_open_file_and_those_shot_with_it() {
    use std::time::{Duration, SystemTime};
    let dir = temp_dir("panorama-burst");
    let mut frames = panorama_frames(&dir);
    // A fifth file, written long after: another burst.
    let later = dir.join("frame4.tif");
    std::fs::copy(&frames[3], &later).unwrap();
    frames.push(later);
    let gap = planck_engine::stitching::BURST_GAP_S.unsigned_abs();
    let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    // The first four each within the gap of the one before (more than it apart in all); the fifth past it.
    for (k, p) in frames.iter().enumerate() {
        let k = k as u64;
        let at = if k < 4 { start + Duration::from_secs(k * (gap - 1)) } else { start + Duration::from_secs(3 * (gap - 1) + gap + 1) };
        std::fs::File::options().write(true).open(p).unwrap().set_modified(at).unwrap();
    }
    let mut h = harness(Start { file: Some(frames[1].clone()), ..Start::default() });
    settle(&mut h);
    h.state_mut().command("ui.stitch", &json!({ "on": true })).unwrap();
    h.run_steps(2);
    // Until the times it needs are read (the thumbnails, made in the background).
    let burst = |h: &mut Harness<'_, App>| {
        h.get_by_label("Pick the burst the open file belongs to").click();
        h.run_steps(2);
        for _ in 0..5000 {
            h.step();
            if !h.state().strip_loading() {
                h.run_steps(3);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        panic!("thumbnails not made");
    };
    burst(&mut h);
    assert!(h.query_by_label("4 of 5 picked").is_some(), "the first four picked");
    let checked = |h: &Harness<'_, App>, name: &str| {
        h.get_by_role_and_label(Role::CheckBox, name).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
    };
    assert!((0..4).all(|k| checked(&h, &format!("frame{k}.tif"))));
    assert!(!checked(&h, "frame4.tif"));
    // From the last file: it alone.
    h.state_mut().command("file.openAt", &json!({ "index": 4 })).unwrap();
    settle(&mut h);
    burst(&mut h);
    assert!(h.query_by_label("1 of 5 picked").is_some());
    assert!(checked(&h, "frame4.tif"));
    // Asked for while the times are still to be read (nothing made yet: no strip asked for them), then another file
    // opened: the burst asked for was the first one's, and none is picked for the other.
    // The strip off from the start (as saved), so none of the thumbnails is asked for before.
    let prefs = dir.join("cfg").join("prefs.json");
    let mut h = harness(Start { prefs: Some(prefs.clone()), ..Start::default() });
    h.state_mut().command("ui.strip", &json!({ "on": false })).unwrap();
    let mut h = harness(Start { file: Some(frames[1].clone()), prefs: Some(prefs), ..Start::default() });
    settle(&mut h);
    h.state_mut().hold_background(true);
    h.state_mut().command("ui.stitch", &json!({ "on": true })).unwrap();
    h.run_steps(2);
    h.get_by_label("Pick the burst the open file belongs to").click();
    h.run_steps(2);
    assert!(h.query_by_label("0 of 5 picked").is_some(), "still waiting");
    h.state_mut().command("file.open", &json!({ "path": frames[0] })).unwrap();
    assert_eq!(h.state().session().doc().unwrap().path, frames[0]);
    h.state_mut().hold_background(false);
    for _ in 0..5000 {
        h.step();
        if !h.state().strip_loading() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    h.run_steps(3);
    assert!(h.query_by_label("0 of 5 picked").is_some(), "no burst picked for the file opened after");
    // In a browser, other files given under the same names: the file open has the name asked for, but is another.
    let given = |offset: f32| -> Vec<(String, Vec<u8>)> {
        frames
            .iter()
            .take(3)
            .map(|p| {
                let mut t = planck_thermogram::Thermogram::from_bytes(&std::fs::read(p).unwrap()).unwrap();
                let c: Vec<f32> = t.celsius().iter().map(|v| v + offset).collect();
                t = planck_thermogram::Thermogram::new(t.width(), t.height(), c, planck_thermogram::SourceFormat::Tiff).unwrap();
                (planck_engine::file_name(p), planck_thermogram::plain::tiff_bytes(&t).unwrap())
            })
            .collect()
    };
    let prefs = dir.join("cfg-web").join("prefs.json");
    let mut h = harness(Start { browser: true, prefs: Some(prefs.clone()), ..Start::default() });
    h.state_mut().command("ui.strip", &json!({ "on": false })).unwrap();
    let mut h = harness(Start { browser: true, prefs: Some(prefs), ..Start::default() });
    h.state_mut().open_files(given(0.0));
    settle(&mut h);
    h.state_mut().hold_background(true);
    h.state_mut().command("ui.stitch", &json!({ "on": true })).unwrap();
    h.run_steps(2);
    h.get_by_label("Pick the burst the open file belongs to").click();
    h.run_steps(2);
    assert!(h.query_by_label("0 of 3 picked").is_some(), "still waiting");
    let open = h.state().session().doc().unwrap().path.clone();
    h.state_mut().open_files(given(1.0));
    h.run_steps(2);
    assert_eq!(h.state().session().doc().unwrap().path, open, "the same name open");
    h.state_mut().hold_background(false);
    for _ in 0..5000 {
        h.step();
        if !h.state().strip_loading() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    h.run_steps(3);
    assert!(h.query_by_label("0 of 3 picked").is_some(), "no burst picked among the files given after");
}

#[test]
fn in_a_browser_the_panorama_is_stitched_from_the_files_given_and_downloaded() {
    let dir = temp_dir("panorama-web");
    let frames = panorama_frames(&dir);
    let given: Vec<(String, Vec<u8>)> = frames.iter().map(|p| (planck_engine::file_name(p), std::fs::read(p).unwrap())).collect();
    let mut h = harness(Start { browser: true, ..Start::default() });
    h.state_mut().open_files(given.clone());
    settle(&mut h);
    h.get_by_role_and_label(Role::Tab, "Export").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Panorama…").click();
    h.run_steps(2);
    // The first three frames ticked.
    for name in ["frame0.tif", "frame1.tif", "frame2.tif"] {
        h.get_by_role_and_label(Role::CheckBox, name).click();
        h.run_steps(1);
    }
    h.get_by_label("Give the field of view").click();
    h.run_steps(2);
    let stitch = "Stitch the frames picked into a panorama";
    h.get_by_role_and_label(Role::Button, stitch).click();
    h.run_steps(3);
    let downloads = h.state_mut().take_downloads();
    assert_eq!(downloads.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["frame0-panorama.tif"]);
    // The bytes the desktop writes of those three, opened among the files given.
    let opts = planck_thermogram::stitch::Options { fov_deg: Some(30.0), ..Default::default() };
    let session = planck_engine::Session::default();
    assert_eq!(downloads[0].bytes, session.stitch_bytes(&given[..3], opts).unwrap().tiff);
    let status = h.state().session().status.clone();
    assert!(status.starts_with("Stitched 3 of 3 frames into frame0-panorama.tif"), "{status}");
    assert!(h.query_by_label("3 of 3 frames placed").is_some());
    assert_eq!(h.state().session().doc().unwrap().path, PathBuf::from("frame0-panorama.tif"));
    assert_eq!(h.state().session().folder().len(), given.len() + 1);
    // Frames that share nothing (the first and the last, 60° apart): the failure shows, not the last panorama.
    for name in ["frame1.tif", "frame2.tif", "frame3.tif"] {
        h.get_by_role_and_label(Role::CheckBox, name).click();
        h.run_steps(1);
    }
    h.get_by_role_and_label(Role::Button, stitch).click();
    h.run_steps(3);
    assert!(h.state_mut().take_downloads().is_empty());
    assert!(h.state().session().status.starts_with("error: "), "{}", h.state().session().status);
    assert!(h.query_by_label("3 of 3 frames placed").is_none());
    assert!(h.query_by_label("Last panorama").is_none());
}

#[test]
fn the_wheel_over_the_report_zooms_its_page_about_the_pointer() {
    let dir = temp_dir("report-zoom");
    std::fs::copy(testfile("flir_c2.jpg"), dir.join("a.jpg")).unwrap();
    let mut h = harness(Start { file: Some(dir.join("a.jpg")), ..Start::default() });
    settle(&mut h);
    // Opened from the View tab (no longer from Export).
    h.get_by_role_and_label(Role::Tab, "Export").click();
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::Button, "Report").is_none() && h.query_by_role_and_label(Role::Button, "Report…").is_none());
    h.get_by_role_and_label(Role::Tab, "View").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Report").click();
    h.run_steps(4);
    let page = h.get_by_label("Report page").rect();
    assert_eq!(h.state().report_zoom(), (1.0, egui::Vec2::ZERO), "fitted as opened");
    let wheel = |h: &mut Harness<'_, App>, at: egui::Pos2, dy: f32| {
        h.event(egui::Event::PointerMoved(at));
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, dy),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        });
        // egui spreads a wheel's turn over a few frames.
        h.run_steps(40);
    };
    // Up over the page's upper left quarter: larger, about the pointer (the point under it stays put, so the page's
    // middle moves away from it).
    let at = page.min + page.size() / 4.0;
    wheel(&mut h, at, 400.0);
    let (zoom, pan) = h.state().report_zoom();
    assert!(zoom > 1.5, "{zoom}");
    assert!(pan.x > 0.0 && pan.y > 0.0, "{pan:?}");
    // Down, far: back to fitting, not smaller, and the page back in the middle.
    wheel(&mut h, at, -5000.0);
    assert_eq!(h.state().report_zoom(), (1.0, egui::Vec2::ZERO));
    // Up, far: at most eight times.
    wheel(&mut h, at, 5000.0);
    assert!((h.state().report_zoom().0 - 8.0).abs() < 1e-3);
    // The ribbon's Fit, while the report shows: the page fitted again; Zoom in: larger about the middle.
    h.state_mut().command("ui.fit", &serde_json::Value::Null).unwrap();
    h.run_steps(3);
    assert_eq!(h.state().report_zoom(), (1.0, egui::Vec2::ZERO));
    h.state_mut().command("ui.zoomIn", &serde_json::Value::Null).unwrap();
    h.run_steps(3);
    assert!((h.state().report_zoom().0 - 1.25).abs() < 1e-3, "{:?}", h.state().report_zoom());
    // The F key fits the page too (not the picture hidden behind it).
    h.key_press(Key::F);
    h.run_steps(3);
    assert_eq!(h.state().report_zoom(), (1.0, egui::Vec2::ZERO));
    // Zoomed in, with a block tool chosen: the middle button's drag still moves the page, and draws no block.
    wheel(&mut h, page.center(), 1500.0);
    h.get_by_role_and_label(Role::Button, "Title block tool").click();
    h.run_steps(2);
    let blocks = h.state().session().report_layout().unwrap().blocks.len();
    let before = h.state().report_zoom().1;
    let (from, to) = (page.center(), page.center() + egui::vec2(-60.0, -40.0));
    h.event(egui::Event::PointerMoved(from));
    h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Middle, pressed: true, modifiers: egui::Modifiers::NONE });
    h.run_steps(2);
    for k in 1..=6 {
        h.event(egui::Event::PointerMoved(from + (to - from) * (k as f32 / 6.0)));
        h.run_steps(1);
    }
    h.event(egui::Event::PointerButton { pos: to, button: egui::PointerButton::Middle, pressed: false, modifiers: egui::Modifiers::NONE });
    h.run_steps(3);
    let moved = h.state().report_zoom().1 - before;
    assert!(moved.x < -20.0 && moved.y < -10.0, "{moved:?}");
    assert_eq!(h.state().session().report_layout().unwrap().blocks.len(), blocks);
    // A zoom asked for while a block is dragged waits until it is let go (the block follows the pointer at the scale
    // it began at).
    h.key_press(Key::Escape);
    h.state_mut().command("ui.fit", &serde_json::Value::Null).unwrap();
    h.run_steps(3);
    let layout = h.state().session().report_layout().unwrap();
    let (pw, _) = layout.size_mm();
    let k = page.width() / pw;
    let [x, y, w, bh] = layout.blocks[0].at;
    let from = page.min + egui::vec2(x + w / 2.0, y + bh / 2.0) * k;
    h.event(egui::Event::PointerMoved(from));
    h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE });
    h.run_steps(2);
    for d in 1..=5 {
        h.event(egui::Event::PointerMoved(from + egui::vec2(4.0 * d as f32, 3.0 * d as f32)));
        h.run_steps(1);
    }
    h.state_mut().command("ui.zoomIn", &serde_json::Value::Null).unwrap();
    h.run_steps(3);
    assert_eq!(h.state().report_zoom().0, 1.0, "waits while the block is dragged");
    let to = from + egui::vec2(20.0, 15.0);
    h.event(egui::Event::PointerButton { pos: to, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE });
    h.run_steps(4);
    assert!((h.state().report_zoom().0 - 1.25).abs() < 1e-3, "then done: {:?}", h.state().report_zoom());
    // The block moved as far as the pointer went at the scale the drag began at.
    let moved = h.state().session().report_layout().unwrap().blocks[0].at;
    assert!(((moved[0] - x) - 20.0 / k).abs() < 1.0 && ((moved[1] - y) - 15.0 / k).abs() < 1.0, "{moved:?} from {x}, {y}");
}

#[test]
fn a_file_compared_shows_beside_the_file_shown_and_moves_with_it() {
    let dir = temp_dir("compare-tab");
    for (name, base) in [("a.tif", 10.0), ("b.tif", 40.0)] {
        let celsius = (0..80 * 60).map(|i| base + (i % 80) as f32 / 4.0).collect();
        planck_thermogram::plain::write_tiff(
            &planck_thermogram::Thermogram::new(80, 60, celsius, planck_thermogram::SourceFormat::Tiff).unwrap(),
            &dir.join(name),
        )
        .unwrap();
    }
    let mut h = harness(Start { file: Some(dir.join("a.tif")), ..Start::default() });
    settle(&mut h);
    // No comparison yet: no tab, and showing it is refused with the way to get one.
    assert!(h.query_by_role_and_label(Role::Tab, "Compare").is_none());
    let why = h.state_mut().command("ui.compare", &json!({ "on": true })).unwrap_err();
    assert!(why.contains("View › Compare"), "{why}");
    // View › Compare… lists the folder's other file (not the file shown); choosing it shows the Compare tab.
    h.state_mut().command("ui.strip", &json!({ "on": false })).unwrap();
    h.get_by_role_and_label(Role::Tab, "View").click();
    h.run_steps(2);
    let named = |h: &Harness<'_, App>, name: &str| h.query_all_by_label(name).count();
    let (a, b) = (named(&h, "a.tif"), named(&h, "b.tif"));
    h.get_by_role_and_label(Role::Button, "Compare…").click();
    h.run_steps(2);
    assert_eq!(named(&h, "a.tif"), a, "not the file shown");
    assert_eq!(named(&h, "b.tif"), b + 1);
    h.query_all_by_label("b.tif").last().unwrap().click();
    h.run_steps(4);
    assert!(h.query_by_role_and_label(Role::Tab, "Compare").is_some());
    assert_eq!(h.state().compare_view(), (true, 1.0, egui::vec2(0.5, 0.5)));
    assert_eq!(h.state().session().compared_path().unwrap().file_name().unwrap(), "b.tif");
    // The range covers both files (10..29.75 and 40..59.75 °C).
    assert_eq!(h.state().session().view().range, (10.0, 59.75));
    // The wheel over either side zooms both, about the pointer.
    // Over the left picture's upper left part.
    let at = h.get_by_role_and_label(Role::Tab, "Thermal image").rect().left_bottom() + egui::vec2(60.0, 80.0);
    h.event(egui::Event::PointerMoved(at));
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, 400.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(40);
    let (_, zoom, center) = h.state().compare_view();
    assert!(zoom > 1.5, "{zoom}");
    assert!(center.x < 0.5 && center.y < 0.5, "toward the pointer, up and left: {center:?}");
    // The ribbon's Fit while the tab shows: both fitted again (not the thermal image's zoom).
    h.state_mut().command("ui.fit", &serde_json::Value::Null).unwrap();
    h.run_steps(3);
    assert_eq!(h.state().compare_view(), (true, 1.0, egui::vec2(0.5, 0.5)));
    // A measuring tool chosen: the thermal image shows, to use it on; the comparison stays.
    h.state_mut().command("ui.tool", &json!({ "tool": "spot" })).unwrap();
    h.run_steps(2);
    assert!(!h.state().compare_view().0);
    assert!(h.query_by_role_and_label(Role::Tab, "Compare").is_some());
    h.get_by_role_and_label(Role::Tab, "Compare").click();
    h.run_steps(2);
    assert!(h.state().compare_view().0);
    // The report shown hides it, and the other way round.
    h.state_mut().command("ui.report", &json!({ "on": true })).unwrap();
    h.run_steps(2);
    assert!(!h.state().compare_view().0);
    h.state_mut().command("ui.compare", &json!({ "on": true })).unwrap();
    h.run_steps(2);
    assert!(h.state().compare_view().0);
    assert!(h.query_by_label("Report page").is_none());
    // Closed: the tab goes, the thermal image shows, the range is the file shown's again.
    h.state_mut().command("compare.close", &serde_json::Value::Null).unwrap();
    h.run_steps(3);
    assert!(h.query_by_role_and_label(Role::Tab, "Compare").is_none());
    assert!(!h.state().compare_view().0);
    assert_eq!(h.state().session().view().range, (10.0, 29.75));
    // A thumbnail's menu compares its file too.
    h.state_mut().command("ui.strip", &json!({ "on": true })).unwrap();
    h.run_steps(4);
    h.get_by_role_and_label(Role::Button, "b.tif").click_secondary();
    h.run_steps(2);
    h.get_by_label("Compare with the shown file").click();
    h.run_steps(4);
    assert!(h.state().compare_view().0);
    assert_eq!(h.state().session().compared_path().unwrap().file_name().unwrap(), "b.tif");
}

#[test]
fn in_a_browser_a_file_picked_to_compare_is_dropped_when_the_comparison_changed_meanwhile() {
    let tif = |base: f32| {
        let celsius = (0..16 * 12).map(|i| base + (i % 16) as f32).collect();
        planck_thermogram::plain::tiff_bytes(&planck_thermogram::Thermogram::new(16, 12, celsius, planck_thermogram::SourceFormat::Tiff).unwrap())
            .unwrap()
    };
    let mut h = harness(Start { browser: true, ..Start::default() });
    h.state_mut().open_files(vec![("a.tif".to_owned(), tif(0.0)), ("b.tif".to_owned(), tif(10.0)), ("c.tif".to_owned(), tif(20.0))]);
    settle(&mut h);
    // Other file… asks the page for its picker.
    h.get_by_role_and_label(Role::Tab, "View").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Compare…").click();
    h.run_steps(2);
    h.get_by_label("Other file…").click();
    h.run_steps(2);
    assert!(h.state_mut().take_compare_request());
    // Meanwhile another comparison is chosen: the pick read afterwards doesn't replace it.
    h.state_mut().command("compare.open", &json!({ "index": 2 })).unwrap();
    h.run_steps(2);
    h.state_mut().compare_picked("d.tif", tif(30.0));
    h.run_steps(2);
    assert_eq!(h.state().session().compared_path().unwrap().file_name().unwrap(), "c.tif");
    assert!(h.state().session().status.contains("pick it again"), "{}", h.state().session().status);
    // Asked for and picked with nothing changed in between: compared.
    h.get_by_role_and_label(Role::Button, "Compare…").click();
    h.run_steps(2);
    h.get_by_label("Other file…").click();
    h.run_steps(2);
    assert!(h.state_mut().take_compare_request());
    h.state_mut().compare_picked("d.tif", tif(30.0));
    h.run_steps(2);
    assert_eq!(h.state().session().compared_path().unwrap().file_name().unwrap(), "d.tif");
}

#[test]
fn a_file_compared_is_registered_and_its_difference_shown_from_the_ribbon() {
    // A scene of sharp patches, the second moved 5 px right and 1.5 K warmer.
    let scene = |shift: f32, warmer: f32| {
        let (w, h) = (96usize, 72usize);
        #[allow(clippy::cast_precision_loss)]
        let celsius = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32 + 0.5 - shift, (i / w) as f32 + 0.5);
                let mut c = 15.0 + 0.02 * x + warmer;
                for (cx, cy, r, d) in [(25.0, 20.0, 9.0, 8.0), (65.0, 30.0, 7.0, -6.0), (45.0, 55.0, 11.0, 5.0)] {
                    if (x - cx).hypot(y - cy) < r {
                        c += d;
                    }
                }
                c
            })
            .collect();
        planck_thermogram::plain::tiff_bytes(&planck_thermogram::Thermogram::new(w, h, celsius, planck_thermogram::SourceFormat::Tiff).unwrap())
            .unwrap()
    };
    let mut h = harness(Start { browser: true, ..Start::default() });
    h.state_mut().open_files(vec![("a.tif".to_owned(), scene(0.0, 0.0)), ("b.tif".to_owned(), scene(5.0, 1.5))]);
    settle(&mut h);
    h.get_by_role_and_label(Role::Tab, "View").click();
    h.run_steps(2);
    h.state_mut().command("compare.open", &json!({ "index": 1 })).unwrap();
    h.run_steps(4);
    h.get_by_label("Register").click();
    h.run_steps(4);
    let r = h.state().session().registration().copied().unwrap();
    assert!((r.transform.dx - 5.0).abs() < 0.75, "{r:?}");
    h.get_by_label("Difference").click();
    h.run_steps(4);
    assert!(h.state().session().showing_difference());
    assert!(h.state().compare_view().0, "the Compare tab shows it");
    let d = h.state().session().compared_difference().unwrap().stats.unwrap();
    assert!((d.median - 1.5).abs() < 0.05, "{d:?}");
    // Its colours' span is drawn under it; none from the Adjust menu goes back to the images as they are.
    assert!(h.state().session().difference_span().is_some());
    h.get_by_label("Adjust…").click();
    h.run_steps(2);
    h.get_by_label("None").click();
    h.run_steps(2);
    assert!(h.state().session().registration().is_none());
    // Shown as they are again: the patches' edges disagree.
    assert!(h.state().session().compared_difference().unwrap().stats.unwrap().sd > d.sd);
}

#[test]
fn a_file_compared_is_kept_with_the_analysis_from_the_compare_menu() {
    let tif = |base: f32| {
        #[allow(clippy::cast_precision_loss)]
        let celsius = (0..40 * 30).map(|i| base + (i % 40) as f32 * 0.1).collect();
        planck_thermogram::plain::tiff_bytes(&planck_thermogram::Thermogram::new(40, 30, celsius, planck_thermogram::SourceFormat::Tiff).unwrap())
            .unwrap()
    };
    let mut h = harness(Start { browser: true, ..Start::default() });
    h.state_mut().open_files(vec![("a.tif".to_owned(), tif(10.0)), ("b.tif".to_owned(), tif(12.0))]);
    settle(&mut h);
    h.state_mut().command("measure.add", &json!({ "items": [{ "shape": "5,5,10,10", "name": "Wall" }] })).unwrap();
    h.state_mut().command("compare.open", &json!({ "index": 1 })).unwrap();
    h.get_by_role_and_label(Role::Tab, "View").click();
    h.run_steps(2);
    assert!(!h.state().session().comparison_kept());
    h.get_by_label("Compare…").click();
    h.run_steps(2);
    h.get_by_label("Keep with the analysis").click();
    h.run_steps(2);
    assert!(h.state().session().comparison_kept(), "kept from the menu");
    assert_eq!(h.state().session().kept_pair().unwrap().file, "b.tif");
    // Its measurement read on the file compared: 2 K warmer there.
    let (before, after) = (h.state().session().readings()[0].0.unwrap(), h.state().session().compared_readings().unwrap()[0].unwrap());
    assert!((after.mean - before.mean - 2.0).abs() < 1e-3, "{before:?} → {after:?}");
    // Closed, it stays kept, and is forgotten from the same menu.
    h.state_mut().command("compare.close", &serde_json::Value::Null).unwrap();
    h.run_steps(2);
    assert!(h.state().session().kept_pair().is_some());
    h.get_by_label("Compare…").click();
    h.run_steps(2);
    h.get_by_label("Forget the pair kept (b.tif)").click();
    h.run_steps(2);
    assert!(h.state().session().kept_pair().is_none());
}
