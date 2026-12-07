//! The tools an agent calls: the engine's commands (found and run by id) and read-only views of the session.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use planck_engine::{Session, cmd};
use planck_thermogram::histogram;
use planck_thermogram::palette::RenderFormat;
use serde_json::{Map, Value, json};

use crate::access::{Files, Kind};
use crate::{Server, base64, text};

/// How long a command's background work (the parallax fit, a folder search) is waited for before the reply. Short:
/// no other message is read meanwhile (a ping, file.stopSearch); work still running goes on between calls.
const SETTLE: Duration = Duration::from_secs(10);

/// The least time left for which a paused folder search is taken up again within a call.
const MIN_STEP: Duration = Duration::from_millis(200);

const NAMES: &[&str] = &["list_commands", "run_command", "inspect", "temperature_at", "profile", "histogram", "view"];

pub(crate) fn exists(name: &str) -> bool {
    NAMES.contains(&name)
}

/// The tools with their input schemas, for `tools/list`.
pub(crate) fn list() -> Value {
    let target = json!({
        "index": { "type": "integer", "minimum": 0, "description": "The measurement's place in inspect's list, from 0." },
        "name": { "type": "string", "description": "The measurement's name as shown (ignoring case)." },
    });
    let mut with_bins = target.clone();
    if let Some(m) = with_bins.as_object_mut() {
        m.insert(
            "bins".into(),
            json!({ "type": "integer", "minimum": 1, "maximum": histogram::MAX_BINS, "description": "Equal bins from the lowest to the highest temperature (default 32)." }),
        );
    }
    let read_only = json!({ "readOnlyHint": true, "openWorldHint": false });
    json!([
        {
            "name": "list_commands",
            "title": "List planck's commands",
            "description": "Every action of the viewer, by id: what it does, where the viewer offers it, its parameters, and whether it can run now (and why not).",
            "inputSchema": { "type": "object", "properties": {
                "filter": { "type": "string", "description": "Only commands whose id, label or place contains this (ignoring case)." }
            } },
            "annotations": read_only,
        },
        {
            "name": "run_command",
            "title": "Run a planck command",
            "description": "Runs one command by id with its parameters (a JSON object with only the keys list_commands gives), and waits for the background work it starts. Paths are checked against the server's read and write roots.",
            "inputSchema": { "type": "object", "required": ["id"], "properties": {
                "id": { "type": "string", "description": "The command's id, e.g. file.open or view.mode." },
                "params": { "type": "object", "description": "Its parameters, e.g. {\"path\": \"IR_0001.jpg\"}." }
            } },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false },
        },
        {
            "name": "inspect",
            "title": "Inspect the open thermogram",
            "description": "The open file's format, size, temperature statistics (°C), camera information, the view's settings, and each measurement with its shape and reading (min, max, mean, median, percentiles, standard deviation).",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": read_only,
        },
        {
            "name": "temperature_at",
            "title": "Temperature of one pixel",
            "description": "The temperature (°C) of one thermal pixel, its raw sensor value where the file has one, and its uncertainty when params.uncertainty set any.",
            "inputSchema": { "type": "object", "required": ["x", "y"], "properties": {
                "x": { "type": "integer", "minimum": 0, "description": "From the left, from 0." },
                "y": { "type": "integer", "minimum": 0, "description": "From the top, from 0." }
            } },
            "annotations": read_only,
        },
        {
            "name": "profile",
            "title": "Temperatures along a line",
            "description": "The temperatures along one of the file's lines or polylines (index or name): one sample per pixel step, with its distance along the path, position and °C.",
            "inputSchema": { "type": "object", "properties": target },
            "annotations": read_only,
        },
        {
            "name": "histogram",
            "title": "Histogram of temperatures",
            "description": "How the temperatures of one measurement (index or name), or of the whole image (neither), are spread: counts in equal bins from the lowest to the highest.",
            "inputSchema": { "type": "object", "properties": with_bins },
            "annotations": read_only,
        },
        {
            "name": "view",
            "title": "Look at the picture",
            "description": "The picture as the viewer composes it with the current view mode, palette, range, edges and alignment, as an image.",
            "inputSchema": { "type": "object", "properties": {
                "format": { "type": "string", "enum": ["png", "jpeg"], "description": "png (default; keeps transparency) or jpeg (smaller)." }
            } },
            "annotations": read_only,
        },
    ])
}

/// Runs tool `name`: the content of its result, or why it failed (a tool error the model sees).
pub(crate) fn call(server: &mut Server, name: &str, args: &Map<String, Value>) -> Result<Vec<Value>, String> {
    // Work that finished since the last call (a browse that outlived its wait) is installed first, so a read
    // describes the file now shown. An error it left stays in the status for run_command to report.
    if name != "run_command" {
        server.session.poll();
    }
    match name {
        "list_commands" => list_commands(&server.session, args),
        "run_command" => run_command(server, args),
        "inspect" => inspect(&server.session),
        "temperature_at" => temperature_at(&server.session, args),
        "profile" => profile(&server.session, args),
        "histogram" => histogram(&server.session, args),
        "view" => view(&mut server.session, args),
        _ => Err(format!("unknown tool {name:?}")),
    }
}

fn pretty(v: &impl serde::Serialize) -> Result<Vec<Value>, String> {
    serde_json::to_string_pretty(v).map(|s| vec![text(&s)]).map_err(|e| e.to_string())
}

fn string<'a>(args: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(v) => Err(format!("{key}: a string, not {v}")),
    }
}

fn count(args: &Map<String, Value>, key: &str) -> Result<Option<usize>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_u64().and_then(|n| usize::try_from(n).ok()).map(Some).ok_or_else(|| format!("{key}: a whole number from 0, not {v}")),
    }
}

fn list_commands(s: &Session, args: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let filter = string(args, "filter")?.map(str::to_lowercase);
    let found: Vec<Value> = cmd::commands()
        .iter()
        .filter(|c| filter.as_ref().is_none_or(|f| [c.id, c.label, c.location].iter().any(|t| t.to_lowercase().contains(f.as_str()))))
        .map(|c| {
            let why = (c.enabled)(s);
            json!({
                "id": c.id,
                "label": c.label,
                "location": c.location,
                "params": c.params,
                "available": why.is_none(),
                "reason": why,
            })
        })
        .collect();
    pretty(&found)
}

/// The command's parameters with its path resolved within the roots (see [`crate::access`]).
fn admit(server: &Server, id: &str, mut params: Map<String, Value>) -> Result<Map<String, Value>, String> {
    let spec = cmd::find(id).ok_or_else(|| format!("unknown command {id:?} (list_commands lists them)"))?;
    let kind = match crate::access::files(id) {
        Some(Files::Read) => Kind::Read,
        Some(Files::Write) => Kind::Write,
        Some(Files::SaveAnalysis) => {
            if params.get("path").is_none_or(Value::is_null) {
                // Beside the open thermogram: that folder must be in the write root too.
                if let Some(doc) = server.session.doc() {
                    server.access.check(&planck_engine::analysis::sidecar_path(&doc.path), Kind::Write)?;
                }
                return Ok(params);
            }
            Kind::Write
        }
        None if spec.keys.contains(&"path") => return Err(format!("{id} is not available over MCP")),
        None => return Ok(params),
    };
    // Anything but a non-empty string is left to the command, which refuses it ("path is required").
    if let Some(Value::String(p)) = params.get("path").filter(|p| p.as_str().is_some_and(|s| !s.is_empty())) {
        let resolved = server.access.check(&PathBuf::from(p), kind)?;
        let resolved = resolved.to_str().ok_or_else(|| format!("{} is not valid UTF-8", resolved.display()))?.to_owned();
        params.insert("path".into(), Value::String(resolved));
    }
    Ok(params)
}

/// Whether work a command waits for is running: a folder search (or an open) or the parallax fit. Thumbnails, which
/// `Session::poll` also reports, are not waited for (the MCP server asks for none, but a session may hold some).
fn busy(s: &Session) -> bool {
    s.searching().is_some() || matches!(s.fit_status(), planck_engine::FitStatus::Running)
}

/// That work done, or `deadline` passed: whether it is still running.
fn settle(s: &mut Session, deadline: Instant) -> bool {
    settle_on(s, deadline, busy)
}

/// The folder search (or open) done, or `deadline` passed, whatever else runs (the fit): whether it still runs.
fn settle_search(s: &mut Session, deadline: Instant) -> bool {
    settle_on(s, deadline, |s| s.searching().is_some())
}

fn settle_on(s: &mut Session, deadline: Instant, busy: fn(&Session) -> bool) -> bool {
    loop {
        s.poll();
        if !busy(s) {
            return false;
        }
        if Instant::now() >= deadline {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn run_command(server: &mut Server, args: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let id = string(args, "id")?.ok_or("id is required")?;
    let params = match args.get("params") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(m)) => m.clone(),
        Some(v) => return Err(format!("params: a JSON object, not {v}")),
    };
    let params = admit(server, id, params)?;
    let s = &mut server.session;
    // Browsing: the direction it goes (the one list of the commands that browse).
    let delta = match id {
        "file.next" => Some(1),
        "file.previous" => Some(-1),
        _ => None,
    };
    // What earlier work left (finished since the last call, or still running) is told apart from this command's. A
    // browse starts a search of its own, replacing any earlier one, so only an earlier search would share its
    // status; a fit still running doesn't make a browse's own failure someone else's.
    s.poll();
    let earlier_running = if delta.is_some() { s.searching().is_some() } else { busy(s) };
    let earlier = s.status.strip_prefix("error: ").map(|e| format!("earlier background work failed: {e}"));
    s.status.clear();
    let generation = s.generation();
    let mut message = s.run(id, &Value::Object(params)).map_err(|e| format!("{id}: {e}"))?;
    // One deadline for the whole call, a search continued past its limit included.
    let deadline = Instant::now() + SETTLE;
    // Browsing waits for the search alone first (a fit still running must not hold up a paused search going on),
    // then, below, for the rest.
    let mut running = if delta.is_some() { settle_search(s, deadline) } else { settle(s, deadline) };
    // As `planck-cli run`: a folder search that paused at its limit goes on, as pressing again would.
    let mut notes: Vec<String> = earlier.into_iter().collect();
    let mut paused = false;
    if let Some(delta) = delta {
        // The search's own state decides (not other work, such as the fit, which may still run).
        while s.searching().is_none() && s.generation() == generation && s.search_paused(delta) && !s.status.starts_with("error: ") {
            // A search is started only with time left to wait for some of it.
            if Instant::now() + MIN_STEP >= deadline {
                paused = true;
                break;
            }
            if let Err(e) = s.step(delta) {
                return Err([format!("{id}: {e}")].into_iter().chain(notes).collect::<Vec<_>>().join("\n"));
            }
            // Whether it ended is the loop's condition (`searching`); what still runs is settled below.
            settle_search(s, deadline);
        }
        running = settle(s, deadline);
    }
    if let Some(e) = s.status.strip_prefix("error: ") {
        if !earlier_running {
            return Err([format!("{id}: {e}")].into_iter().chain(notes).collect::<Vec<_>>().join("\n"));
        }
        // Work was already running when this command started: the failure may be that work's, not this command's.
        notes.push(format!("background work failed (this command's or one started earlier): {e}"));
        s.status.clear();
    }
    if message.is_empty() {
        message = std::mem::take(&mut s.status);
    }
    // Browsing that hasn't opened another file fails, as in `planck-cli run`: what the agent does next would act on
    // the file it meant to leave. It says whether the search ended, paused or still runs.
    if delta.is_some() && s.generation() == generation {
        let why = if s.searching().is_some() {
            "the search is still running and has opened nothing yet; the open file is unchanged until it does (file.stopSearch stops it)".to_owned()
        } else if paused {
            format!("the search paused at its limit without finding a thermogram yet; the open file is unchanged; run {id} again to go on")
        } else if message.is_empty() {
            "no other thermogram was opened; the open file is unchanged".to_owned()
        } else {
            message
        };
        return Err([format!("{id}: {why}")].into_iter().chain(notes).collect::<Vec<_>>().join("\n"));
    }
    if message.is_empty() {
        message = "done".to_owned();
    }
    if running {
        notes.push("background work is still running; it goes on between calls (run_command file.stopSearch stops a search)".to_owned());
    }
    Ok(vec![text(&[message].into_iter().chain(notes).collect::<Vec<_>>().join("\n"))])
}

fn doc(s: &Session) -> Result<&planck_engine::Doc, String> {
    s.doc().ok_or_else(|| "no file is open: run_command file.open {\"path\": …} first".to_owned())
}

fn inspect(s: &Session) -> Result<Vec<Value>, String> {
    let d = doc(s)?;
    let t = &d.t;
    let readings = s.readings();
    let measurements: Vec<Value> = d
        .measurements
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let (reading, uncertainty) = readings.get(i).cloned().unwrap_or((None, None));
            json!({ "index": i, "name": m.display_label(), "shape": m.shape, "celsius": reading, "uncertainty": uncertainty })
        })
        .collect();
    let v = s.view();
    pretty(&json!({
        "file": d.path,
        "format": t.format,
        "width": t.width(),
        "height": t.height(),
        "radiometric": t.is_radiometric(),
        "stats_celsius": t.stats(),
        "visible_photo": t.visible.as_ref().map(|p| (p.width(), p.height())),
        "metadata": t.metadata,
        // The whole view, as the engine keeps it, so a setting added there shows here without a change; the breaks
        // between flat colours are kept apart from it.
        "view": v,
        "breaks_celsius": s.breaks(),
        "measurements": measurements,
        "status": s.status,
    }))
}

fn temperature_at(s: &Session, args: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let (x, y) = (count(args, "x")?.ok_or("x is required")?, count(args, "y")?.ok_or("y is required")?);
    let d = doc(s)?;
    let t = &d.t;
    if x >= t.width() || y >= t.height() {
        return Err(format!("pixel ({x}, {y}) is outside the {}×{} image", t.width(), t.height()));
    }
    let c = t.at(x, y).ok_or_else(|| format!("no temperature at ({x}, {y})"))?;
    let budget = d.propagation.as_ref().map(|p| p.at(t, x, y));
    pretty(&json!({ "x": x, "y": y, "celsius": c, "raw": t.raw_at(x, y), "uncertainty": budget }))
}

/// The measurement `index` or `name` picks; `None` for neither.
fn target(s: &Session, args: &Map<String, Value>) -> Result<Option<usize>, String> {
    match (count(args, "index")?, string(args, "name")?) {
        (Some(_), Some(_)) => Err("index or name, not both".to_owned()),
        (Some(i), None) => {
            let n = doc(s)?.measurements.len();
            if i < n { Ok(Some(i)) } else { Err(format!("index {i}: there are {n} measurements")) }
        }
        (None, Some(name)) => s.find_measurement(name).map(Some),
        (None, None) => Ok(None),
    }
}

fn profile(s: &Session, args: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let i = target(s, args)?.ok_or("index or name is required (a line or polyline)")?;
    let samples = s.profile(i)?;
    pretty(&json!({ "samples": samples }))
}

fn histogram(s: &Session, args: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let index = target(s, args)?;
    let bins = count(args, "bins")?.unwrap_or(32);
    if !(1..=histogram::MAX_BINS).contains(&bins) {
        return Err(format!("bins: 1 to {}", histogram::MAX_BINS));
    }
    doc(s)?;
    let h = s.histogram(index, bins).ok_or("no temperature to count there")?;
    pretty(&*h)
}

fn view(s: &mut Session, args: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let (format, mime) = match string(args, "format")? {
        None | Some("png") => (RenderFormat::Png, "image/png"),
        Some("jpeg" | "jpg") => (RenderFormat::Jpeg, "image/jpeg"),
        Some(f) => return Err(format!("format: png or jpeg, not {f:?}")),
    };
    doc(s)?;
    settle(s, Instant::now() + SETTLE);
    let bytes = s.render_bytes(format)?;
    Ok(vec![json!({ "type": "image", "data": base64::encode(&bytes), "mimeType": mime })])
}
