//! The viewer driven headless (no window, no display): egui_kittest runs the real app and finds controls through
//! their accessibility labels.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{self, Key, Theme, ThemePreference};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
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
fn the_theme_menu_switches_the_theme() {
    let mut h = harness(Start::default());
    h.run_steps(2);
    h.get_by_label("Theme").click();
    h.run_steps(2);
    h.get_by_label("Light").click();
    h.run_steps(2);
    assert_eq!(h.state().theme(), ThemePreference::Light);
    assert_eq!(h.ctx.theme(), Theme::Light);
}

#[test]
fn ui_commands_check_their_parameters() {
    let mut h = harness(Start::default());
    // Every listed command is one the window runs (it checks its parameters rather than not knowing it).
    for (id, params) in UI_COMMANDS {
        assert!(!params.is_empty());
        let e = h.state_mut().command(id, &json!({})).unwrap_err();
        assert!(!e.starts_with("unknown command"), "{id}: {e}");
    }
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
    // + Spot adds a measurement in the middle.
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
        settle(&mut h);
        h.check_accessibility();
        h.get_by_label("Theme").click();
        h.run_steps(2);
        h.check_accessibility();
    }
}
