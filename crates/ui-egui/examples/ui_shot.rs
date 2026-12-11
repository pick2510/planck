//! Screenshots of the viewer without a window or display (no Xvfb): the real app runs in egui_kittest and is
//! drawn offscreen with wgpu, following a script.
//!
//! ```text
//! cargo run -p planck-ui-egui --example ui_shot -- SCRIPT.jsonl [SCRIPT.jsonl …]
//! ```
//!
//! A script has one JSON object per line; blank lines and lines starting with `#` are skipped. The first line may
//! set the window:
//! `{"width": 1366, "height": 800, "pixelsPerPoint": 2, "theme": "light", "browser": false, "pointer": true}`
//! (these are the defaults, with the theme following the system, which is dark here). `"pointer": false` leaves out
//! the harness's arrow where the pointer is (to see planck's own cursors alone). `"browser": true` shows the
//! viewer as the web page does (files given as bytes, choosers and downloads instead of the system's dialogs;
//! downloads are dropped). Then, one per line:
//!
//! | Step | Does |
//! |---|---|
//! | `{"open": "path"}` | opens a file as the Open dialog does (relative to the script's folder); in browser mode, that one file as the page's picker gives it (by name and bytes, no folder to browse) |
//! | `{"cmd": "id", "params": {…}}` | runs a command by id: the engine's (`planck-cli commands`) or the window's (`ui.*`); for `mask.importEmissivity`, a relative `path` is taken from the script's folder (every other command's from the current folder) |
//! | `{"pick": "path"}` | in browser mode, hands that file (relative to the script's folder) to the page's picker for one file that a control asked for (Import emissivity image…, Load sensor log…) |
//! | `{"settle": true}` | draws frames until the folder search, the parallax fit and the strip's thumbnails are done |
//! | `{"steps": n}` | draws `n` frames |
//! | `{"click": "label", "role": "button", "right": false}` | clicks the control with that accessible label (role optional: `button` or `tab`), with the primary button or the right one (in its middle) |
//! | `{"key": "ArrowRight", "ctrl": false, "shift": false}` | presses a key (egui's key names) |
//! | `{"type": "text"}` | types text into the focused field |
//! | `{"hover": [x, y]}` | moves the pointer (points from the window's top left) |
//! | `{"drag": [x, y], "to": [x, y], "shift": false, "held": false}` | drags with the primary button (held: not let go, to see it mid-drag) |
//! | `{"clickAt": [x, y], "double": false, "right": false}` | clicks (or double-clicks) there, with the primary button or the right one |
//! | `{"scroll": [x, y], "dy": 120}` | scrolls the wheel there |
//! | `{"shot": "out.png"}` | saves the window as PNG (relative to the current folder) |
//!
//! Exit status: 0 done, 1 a step failed (a command error, a control not found, rendering), 2 a bad script. Errors
//! name the script and line.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use eframe::egui::{self, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, TouchPhase, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use egui_system_font_provider::SystemFontProvider;
use planck_ui_egui::{App, Start, theme};
use serde_json::{Map, Value};

/// Most pixels on a side of a screenshot.
const MAX_PIXELS: f32 = 8192.0;

/// A failed step (exit 1) or a script that can't be run (exit 2).
enum Failure {
    Step(String),
    Script(String),
}

fn main() -> ExitCode {
    let scripts: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if scripts.is_empty() {
        eprintln!("usage: ui_shot SCRIPT.jsonl [SCRIPT.jsonl …]");
        return ExitCode::from(2);
    }
    for script in &scripts {
        match run_script(script) {
            Ok(()) => {}
            Err(Failure::Step(e)) => {
                eprintln!("error: {e}");
                return ExitCode::from(1);
            }
            Err(Failure::Script(e)) => {
                eprintln!("error: {e}");
                return ExitCode::from(2);
            }
        }
    }
    ExitCode::SUCCESS
}

fn run_script(script: &Path) -> Result<(), Failure> {
    let text = std::fs::read_to_string(script).map_err(|e| Failure::Script(format!("{}: {e}", script.display())))?;
    let base = script.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut steps: Vec<(usize, Map<String, Value>)> = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let at = format!("{}:{}", script.display(), i + 1);
        match serde_json::from_str::<Value>(line) {
            Ok(Value::Object(m)) => steps.push((i + 1, m)),
            Ok(_) => return Err(Failure::Script(format!("{at}: each line is a JSON object"))),
            Err(e) => return Err(Failure::Script(format!("{at}: {e}"))),
        }
    }
    // The window, from the first line if it holds no step.
    let mut size = (1366.0_f32, 800.0_f32);
    let mut ppp = 2.0_f32;
    let mut pointer = true;
    let mut start = Start::default();
    if let Some((line, first)) = steps.first()
        && first.keys().all(|k| matches!(k.as_str(), "width" | "height" | "pixelsPerPoint" | "theme" | "browser" | "pointer"))
    {
        let at = format!("{}:{line}", script.display());
        let num = |k: &str, lo: f32, hi: f32| -> Result<Option<f32>, Failure> {
            match first.get(k) {
                None => Ok(None),
                #[allow(clippy::cast_possible_truncation)]
                Some(v) => match v.as_f64().map(|f| f as f32).filter(|f| (lo..=hi).contains(f)) {
                    Some(f) => Ok(Some(f)),
                    None => Err(Failure::Script(format!("{at}: {k} is a number from {lo} to {hi}"))),
                },
            }
        };
        size.0 = num("width", 320.0, 4096.0)?.unwrap_or(size.0);
        size.1 = num("height", 240.0, 4096.0)?.unwrap_or(size.1);
        ppp = num("pixelsPerPoint", 0.5, 4.0)?.unwrap_or(ppp);
        // The largest image every GPU renders.
        if size.0 * ppp > MAX_PIXELS || size.1 * ppp > MAX_PIXELS {
            return Err(Failure::Script(format!("{at}: width and height times pixelsPerPoint are at most {MAX_PIXELS} pixels")));
        }
        if let Some(t) = first.get("theme") {
            let choice = t.as_str().and_then(theme::parse_choice);
            start.theme = Some(choice.ok_or_else(|| Failure::Script(format!("{at}: theme is system, light or dark")))?);
        }
        if let Some(b) = first.get("browser") {
            start.browser = b.as_bool().ok_or_else(|| Failure::Script(format!("{at}: browser is true or false")))?;
        }
        if let Some(b) = first.get("pointer") {
            pointer = b.as_bool().ok_or_else(|| Failure::Script(format!("{at}: pointer is true or false")))?;
        }
        steps.remove(0);
    }
    let mut h: Harness<'static, App> = Harness::builder()
        .with_size(vec2(size.0, size.1))
        .with_pixels_per_point(ppp)
        .with_render_cursor(pointer)
        .allow_missing_glyphs()
        .with_context_setup(|ctx| ctx.add_font_provider(Arc::new(SystemFontProvider::new())))
        // The default renderer is wgpu, made on the first `shot`, inside its guard: a missing GPU fails that step.
        .build_eframe(move |_| App::new(start));
    h.run_steps(2);
    for (line, step) in &steps {
        let at = format!("{}:{line}", script.display());
        run_step(&mut h, step, &base).map_err(|f| match f {
            Failure::Step(e) => Failure::Step(format!("{at}: {e}")),
            Failure::Script(e) => Failure::Script(format!("{at}: {e}")),
        })?;
        // A browser's saved files, dropped rather than kept until the end.
        drop(h.state_mut().take_downloads());
    }
    Ok(())
}

fn point(v: Option<&Value>, what: &str) -> Result<Pos2, Failure> {
    let xy: Option<Vec<f32>> = v.and_then(Value::as_array).map(|a| {
        #[allow(clippy::cast_possible_truncation)]
        a.iter().filter_map(Value::as_f64).map(|f| f as f32).filter(|f| f.is_finite()).collect()
    });
    match xy.as_deref() {
        Some(&[x, y]) => Ok(Pos2::new(x, y)),
        _ => Err(Failure::Script(format!("{what} is [x, y]"))),
    }
}

fn flag(step: &Map<String, Value>, key: &str) -> bool {
    step.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn modifiers(step: &Map<String, Value>) -> Modifiers {
    Modifiers { ctrl: flag(step, "ctrl"), command: flag(step, "ctrl"), shift: flag(step, "shift"), alt: flag(step, "alt"), ..Modifiers::NONE }
}

/// Frames until background work is done, the folder strip's thumbnails included (at most about a minute).
fn settle(h: &mut Harness<'_, App>) -> Result<(), Failure> {
    // Settled after a few quiet frames in a row: a frame may scroll the strip and so ask for more thumbnails.
    let mut quiet = 0;
    for _ in 0..12_000 {
        h.step();
        if h.state().busy() || h.state().strip_loading() {
            quiet = 0;
        } else {
            quiet += 1;
            if quiet >= 5 {
                return Ok(());
            }
            continue;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    Err(Failure::Step("background work did not finish".to_owned()))
}

fn run_step(h: &mut Harness<'_, App>, step: &Map<String, Value>, base: &Path) -> Result<(), Failure> {
    let actions = ["open", "cmd", "pick", "settle", "steps", "click", "key", "type", "hover", "drag", "clickAt", "scroll", "shot"];
    let options = ["params", "role", "ctrl", "shift", "alt", "to", "dy", "double", "right", "held"];
    if let Some(k) = step.keys().find(|k| !actions.contains(&k.as_str()) && !options.contains(&k.as_str())) {
        return Err(Failure::Script(format!("unknown step field {k:?}")));
    }
    if step.keys().filter(|k| actions.contains(&k.as_str())).count() != 1 {
        return Err(Failure::Script(format!("a step does exactly one of {}", actions.join(", "))));
    }
    let text = |k: &str| step.get(k).and_then(Value::as_str);
    if let Some(path) = step.get("open") {
        let path = path.as_str().ok_or_else(|| Failure::Script("open takes a path".to_owned()))?;
        // Without `..`, so the path the inspector shows doesn't depend on where the script was run from. Only the
        // folder is resolved: a file that is a link is still browsed beside the link.
        let path = base.join(path);
        let path = match (path.parent().map(std::fs::canonicalize), path.file_name()) {
            (Some(Ok(dir)), Some(name)) => dir.join(name),
            _ => path,
        };
        if h.state().is_browser() {
            // As the page gives a picked file: by name and bytes.
            let bytes = std::fs::read(&path).map_err(|e| Failure::Step(format!("{}: {e}", path.display())))?;
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            h.state_mut().open_files(vec![(name, bytes)]);
        } else {
            h.state_mut().open_path(&path);
        }
        settle(h)?;
        let status = &h.state().session().status;
        if let Some(e) = status.strip_prefix("error: ") {
            return Err(Failure::Step(e.to_owned()));
        }
    } else if let Some(id) = step.get("cmd") {
        let id = id.as_str().ok_or_else(|| Failure::Script("cmd takes a command id".to_owned()))?;
        let mut params = step.get("params").cloned().unwrap_or(Value::Null);
        // An emissivity image or a sensor log beside the script wherever it is run from; other commands' paths as
        // they were.
        if matches!(id, "mask.importEmissivity" | "climate.loadLog")
            && let Some(Value::String(p)) = params.get_mut("path")
            && Path::new(p.as_str()).is_relative()
        {
            *p = base.join(p.as_str()).to_string_lossy().into_owned();
        }
        let before = h.state().session().status.clone();
        h.state_mut().command(id, &params).map_err(|e| Failure::Step(format!("{id}: {e}")))?;
        settle(h)?;
        // Background work the command started (a folder search) reports its failure in the status line; an error
        // left there by an earlier step is not this command's.
        let status = &h.state().session().status;
        if let Some(e) = status.strip_prefix("error: ").filter(|_| *status != before) {
            return Err(Failure::Step(format!("{id}: {e}")));
        }
    } else if let Some(p) = step.get("pick") {
        let p = p.as_str().ok_or_else(|| Failure::Script("pick takes a path".to_owned()))?;
        let path = base.join(p);
        let bytes = std::fs::read(&path).map_err(|e| Failure::Step(format!("{}: {e}", path.display())))?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if h.state_mut().take_sensor_log_request() {
            if !h.state_mut().sensor_log_picked(&name, bytes) {
                return Err(Failure::Step(format!("{name}: {}", h.state().session().status)));
            }
        } else if h.state_mut().take_emissivity_request() {
            h.state_mut().import_emissivity(&name, &bytes);
        } else {
            return Err(Failure::Step("no control asked for the page's picker".to_owned()));
        }
        settle(h)?;
    } else if let Some(v) = step.get("settle") {
        if v != &Value::Bool(true) {
            return Err(Failure::Script("settle takes true".to_owned()));
        }
        settle(h)?;
    } else if let Some(n) = step.get("steps") {
        let n = n.as_u64().filter(|n| *n <= 10_000).ok_or_else(|| Failure::Script("steps is a number up to 10000".to_owned()))?;
        h.run_steps(usize::try_from(n).unwrap_or(0));
    } else if let Some(label) = text("click") {
        // All matches, then exactly one: a label shown twice is the script's to make precise, not a crash.
        let nodes: Vec<_> = match text("role") {
            None => h.query_all_by_label(label).collect(),
            Some("button") => h.query_all_by_role_and_label(egui::accesskit::Role::Button, label).collect(),
            Some("tab") => h.query_all_by_role_and_label(egui::accesskit::Role::Tab, label).collect(),
            Some(r) => return Err(Failure::Script(format!("unknown role {r:?} (button or tab)"))),
        };
        match nodes.as_slice() {
            [node] if flag(step, "right") => {
                let at = node.rect().center();
                h.event(Event::PointerMoved(at));
                h.step();
                for pressed in [true, false] {
                    h.input_mut().events.push(Event::PointerButton {
                        pos: at,
                        button: PointerButton::Secondary,
                        pressed,
                        modifiers: modifiers(step),
                    });
                }
                h.step();
            }
            [node] => node.click(),
            [] => return Err(Failure::Step(format!("no control labelled {label:?}"))),
            more => {
                return Err(Failure::Step(format!(
                    "{} controls labelled {label:?} (a click needs a label shown once; \"role\": \"button\" narrows it)",
                    more.len()
                )));
            }
        }
        h.run_steps(2);
    } else if let Some(name) = text("key") {
        let key = Key::from_name(name).ok_or_else(|| Failure::Script(format!("no key named {name:?} (egui's key names, e.g. ArrowRight)")))?;
        h.key_press_modifiers(modifiers(step), key);
        h.run_steps(2);
    } else if let Some(t) = text("type") {
        h.event(Event::Text(t.to_owned()));
        h.run_steps(2);
    } else if step.contains_key("hover") {
        h.hover_at(point(step.get("hover"), "hover")?);
        h.run_steps(2);
    } else if step.contains_key("clickAt") {
        let at = point(step.get("clickAt"), "clickAt")?;
        let m = modifiers(step);
        let times = if flag(step, "double") { 2 } else { 1 };
        let button = if flag(step, "right") { PointerButton::Secondary } else { PointerButton::Primary };
        h.event(Event::PointerMoved(at));
        h.step();
        // All in one frame: the harness moves a quarter second a frame, beyond a double-click's 0.3 s.
        for _ in 0..times {
            for pressed in [true, false] {
                h.input_mut().events.push(Event::PointerButton { pos: at, button, pressed, modifiers: m });
            }
        }
        h.step();
        h.run_steps(2);
    } else if step.contains_key("drag") {
        let (from, to) = (point(step.get("drag"), "drag")?, point(step.get("to"), "to")?);
        let m = modifiers(step);
        h.event(Event::PointerMoved(from));
        h.event_modifiers(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: m }, m);
        h.step();
        for i in 1..=8 {
            #[allow(clippy::cast_precision_loss)]
            let p = from + (to - from) * (i as f32 / 8.0);
            h.event_modifiers(Event::PointerMoved(p), m);
            h.step();
        }
        if !flag(step, "held") {
            h.event_modifiers(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: m }, m);
        }
        h.run_steps(2);
    } else if step.contains_key("scroll") {
        let at = point(step.get("scroll"), "scroll")?;
        #[allow(clippy::cast_possible_truncation)]
        let dy = step.get("dy").and_then(Value::as_f64).map(|f| f as f32).filter(|f| f.is_finite()).unwrap_or(120.0);
        h.event(Event::PointerMoved(at));
        h.event(Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0.0, dy),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Wheel,
            modifiers: modifiers(step),
        });
        h.run_steps(2);
    } else if let Some(out) = text("shot") {
        let out = PathBuf::from(out);
        h.run_steps(2);
        // Without a usable GPU the renderer panics on setup: that is a failed step, not a crash.
        let image = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| h.render()))
            .map_err(|_| Failure::Step("rendering failed (no usable GPU adapter?)".to_owned()))?
            .map_err(|e| Failure::Step(format!("rendering: {e}")))?;
        image.save(&out).map_err(|e| Failure::Step(format!("{}: {e}", out.display())))?;
        println!("{}", out.display());
    } else {
        return Err(Failure::Script("a step needs one of open, cmd, settle, steps, click, key, type, hover, drag, scroll, shot".to_owned()));
    }
    Ok(())
}
