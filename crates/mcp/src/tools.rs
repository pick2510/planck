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
pub(crate) const SETTLE: Duration = Duration::from_secs(10);

/// The least time left for which a paused folder search is taken up again within a call.
const MIN_STEP: Duration = Duration::from_millis(200);

const NAMES: &[&str] = &["list_commands", "run_command", "inspect", "temperature_at", "profile", "histogram", "view", "report", "stitch_report"];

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
            "description": "Runs one command by id with its parameters (a JSON object with only the keys list_commands gives; file.openAt also takes `name`, the name inspect listed for that index, to have the index checked; a name with the replacement character � can't check it; an index alone, unchecked, opens the file at that number when the call runs), and waits for the background work it starts. Paths are checked against the server's read and write roots.",
            "inputSchema": { "type": "object", "required": ["id"], "properties": {
                "id": { "type": "string", "description": "The command's id, e.g. file.open or view.mode." },
                "params": { "type": "object", "description": "Its parameters, e.g. {\"path\": \"IR_0001.jpg\"}." }
            } },
            // It can replace a file in the write root (an export over an earlier one).
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "openWorldHint": false },
        },
        {
            "name": "inspect",
            "title": "Inspect the open thermogram",
            "description": "The open file's format, size, temperature statistics (°C), camera information, the view's settings, each measurement with its shape and reading (min, max, mean, median, percentiles, standard deviation), its share at risk of mould or condensation (at_risk, %, with the inside climate) and where the parameters it is read with come from (read_with: the file's, changed or local, and the measurements whose local parameters, the mask regions, and the emissivity image, part of it is read with), the differences between them, the formulas with their values (temperatures in formula_unit, the unit shown), the alarm thresholds (limits in °C, or with on: fRsi, or K for insideDifference) with each measurement's verdict (crossed, clear, undecided, no reading, no climate), each measurement's size on the object (length in m, area in m², a spot's pixel width) and the scale it comes from (field of view, object distance; set with size.set), the emissivity mask (mask: regions with their shape and parameters), the emissivity image (emissivity_image: the file it came from, its size, how many pixels it gives an emissivity and their range; null without one), the notes, a panorama's frames (panorama_frames, null for another image) and the report page's layout (report: null for the built-in one; docs/report.md), the inside climate (climate: air °C, humidity % and outside °C given with climate.set, its dewPoint °C, frsiMin (the minimum fRsi worked out as EN ISO 13788 does, with outside) and risk: the limits risk.set gave, the critical surface temperature °C and whether those at risk are shown; null without one), the parallax fit's state, and the folder: `folder` lists at most 1000 thermograms around the open one; the one at position i is file.openAt index folder_from + i (give its name too, as `name`, to have the index checked against the folder now); folder_index is the open one's index, folder_count all of them; the file compared (compared: its readings, registration, difference, the file shown's measurements read on it with their change as shown_measurements, and whether it is kept with the analysis), and the comparison the analysis keeps (kept_comparison, open or not). Paths are from the read root.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": read_only,
        },
        {
            "name": "temperature_at",
            "title": "Temperature of one pixel",
            "description": "The temperature (°C) of one thermal pixel, its raw sensor value where the file has one, its uncertainty when params.uncertainty set any, and local_parameters_of: the measurement whose local parameters read it (the one listed last where several cover it), null where the image's parameters read it (the file's, or as params.set changed them), mask: the emissivity mask's region that reads it, null for none (a measurement's local parameters win over the mask), emissivity_image: the emissivity the emissivity image gives it where that reads it, null where none does (the mask and a measurement's local parameters win over the image), surface_humidity: the inside air's relative humidity (%) at its surface, from climate.set's climate, null without one, frsi: its temperature factor, with climate.set's outside temperature, null without one, and panorama_frame: in a panorama, the frame whose temperature it holds, null elsewhere.",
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
            "name": "stitch_report",
            "title": "What stitching found",
            "description": "The last panorama stitched in this session (run_command stitch.run): its size and span in degrees, each frame placed (name, yaw to the right from the first column, pitch up, roll, field of view, degrees), the frames left out, and each pair of frames matched (score, overlap, runner_up and lead, whether accepted, residual_deg after placing, and how much their temperatures disagree where they overlap: median_k, p95_k, max_k), the field of view refined from a full circle (fov_refined: given_deg, found_deg, turning_deg; null unless refineFov), the lens distortion stitched with (distortion, a share at the frames' corners, 0 for none) and, estimated, how well the pairs agreed without and with it (distortion_fit: corner, score_without, score_with; null unless estimateDistortion), with the notes. docs/stitching.md.",
            "inputSchema": { "type": "object", "properties": {} },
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
        {
            "name": "report",
            "title": "Look at the report page",
            "description": "The open file's report page as an image (docs/report.md): the layout inspect's report gives (null: the built-in one), on A4, US Letter or custom paper at its dpi (300 unless set), with the measurements, plots, parameters, provenance and notes. report.set, report.paper, report.fitPage, report.dpi, report.textScale and notes.set change it; export.report saves it.",
            "inputSchema": { "type": "object", "properties": {
                "format": { "type": "string", "enum": ["png", "jpeg"], "description": "png (default) or jpeg (smaller)." }
            } },
            "annotations": read_only,
        },
    ])
}

/// Runs tool `name`: the content of its result, or why it failed (a tool error the model sees).
///
/// Background work may outlive its call (a browse or an open past its wait) and end between calls. Two plain rules
/// keep the agent's picture right, without guessing whose work did what:
/// - what such work left in the status is passed on once, as it is, in the next reply (`take_in`): first, as it
///   was taken in (a file it opened installed) before the tool ran, so the tool acted on what it says;
/// - every reply ends with the open file whenever it differs from the one the previous reply ended with.
pub(crate) fn call(server: &mut Server, name: &str, args: &Map<String, Value>) -> Result<Vec<Value>, String> {
    // An unknown name is refused before anything is taken in, so the news isn't spent on a reply the agent ignores.
    if !exists(name) {
        return Err(format!("unknown tool {name:?}"));
    }
    // Kept on the server until the reply is built, so a panic in the tool still passes it on (lib.rs).
    server.pending = take_in(&mut server.session);
    let mut content = match name {
        "list_commands" => list_commands(&server.session, args),
        "run_command" => run_command(server, args),
        "inspect" => inspect(&server.session, server.access.read_root()),
        "temperature_at" => temperature_at(&server.session, args),
        "profile" => profile(&server.session, args),
        "histogram" => histogram(&server.session, args),
        "stitch_report" => match server.session.stitch_report() {
            Some(r) => Ok(vec![text(&serde_json::to_string_pretty(r).map_err(|e| e.to_string())?)]),
            None if server.session.stitching() => Err("a panorama is still being stitched (run_command stitch.stop stops it)".to_owned()),
            None => Err("no panorama has been stitched in this session: run_command stitch.run first".to_owned()),
        },
        "view" => {
            // The wait comes first, and what it brought (a file opened) is news told before the picture, which shows
            // that file; work still running then is said after it.
            // Its arguments are checked before the wait, so a wrong one is refused at once.
            let running = view_format(args).is_ok() && doc(&server.session).is_ok() && settle(&mut server.session, Instant::now() + server.wait);
            let during = taken(&mut server.session);
            server.pending.extend(during.iter().map(|t| said("from background work started earlier", t)));
            view(&mut server.session, args).map(|mut c| {
                if running {
                    c.push(text("background work is still running; the picture shows what is open now"));
                }
                c
            })
        }
        "report" => report(&mut server.session, args),
        // `exists` above admits only the names listed.
        _ => Err(format!("unknown tool {name:?}")),
    };
    // Taken in before the tool ran: told first, as it came first.
    let first = std::mem::take(&mut server.pending);
    let notes = closing_notes(server, "from background work started earlier");
    match &mut content {
        Ok(c) => {
            if !first.is_empty() {
                c.insert(0, text(&first.join("\n")));
            }
            if !notes.is_empty() {
                c.push(text(&notes.join("\n")));
            }
        }
        Err(e) => *e = first.into_iter().chain([std::mem::take(e)]).chain(notes).collect::<Vec<_>>().join("\n"),
    }
    content
}

/// What a reply passes on besides the tool's own result: the news taken in before it ran, what background work said
/// while it waited (view settles first; run_command takes its own), and the open file when it changed since the
/// last reply. Also for a reply to a tool that panicked (lib.rs).
///
/// `whose` labels what the session said meanwhile: background work's after a tool that returned, but after a panic
/// it may be the failed command's own, so it is then told without saying whose.
pub(crate) fn closing_notes(server: &mut Server, whose: &str) -> Vec<String> {
    let during = std::mem::take(&mut server.session.status);
    let during = (!during.is_empty()).then(|| said(whose, &during));
    // The file and its opening (the same file opened again is news too: its measurements start afresh).
    let open = server.session.doc().map(|d| (d.path.clone(), server.session.generation()));
    let notes = std::mem::take(&mut server.pending)
        .into_iter()
        .chain(during)
        .chain((open != server.told).then(|| match &open {
            // Named from the read root where it lies there (two folders may hold the same name).
            Some((p, _)) => format!("the open file is now {}", p.strip_prefix(server.access.read_root()).unwrap_or(p).display()),
            None => "no file is open now".to_owned(),
        }))
        .collect();
    server.told = open;
    notes
}

/// Collects work that finished since the last call (installing a file it opened, so what follows acts on the file
/// shown) and takes what it left in the status, to be passed on once, as it is.
fn take_in(s: &mut Session) -> Vec<String> {
    s.poll();
    taken(s).iter().map(|t| said("from background work since the last call, taken in before this call ran", t)).collect()
}

/// What background work left in the status, taken, and what stitching that ended said when a read or search ending
/// with it said something else last (both are told; neither is passed on again).
fn taken(s: &mut Session) -> Vec<String> {
    let status = std::mem::take(&mut s.status);
    let news = s.take_stitch_news().filter(|n| *n != status);
    (!status.is_empty()).then_some(status).into_iter().chain(news).collect()
}

/// What background work said, labelled: a failure as one ("…: failed: x"), so it reads as the docs say.
fn said(whose: &str, status: &str) -> String {
    match status.strip_prefix("error: ") {
        Some(e) => format!("{whose}, a failure: {e}"),
        None => format!("{whose}: {status}"),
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
        // A whole number written as a float (`1.0`) is one too.
        Some(v) => v
            .as_u64()
            .or_else(|| v.as_f64().filter(|f| f.fract() == 0.0 && *f >= 0.0 && *f < u64::MAX as f64).map(|f| f as u64))
            .and_then(|n| usize::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| format!("{key}: a whole number from 0, not {v}")),
    }
}

fn list_commands(s: &Session, args: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let filter = string(args, "filter")?.map(str::to_lowercase);
    let found: Vec<Value> = cmd::commands()
        .iter()
        .filter(|c| filter.as_ref().is_none_or(|f| [c.id, c.label, c.location].iter().any(|t| t.to_lowercase().contains(f.as_str()))))
        .map(|c| {
            let offered = crate::access::files(c.id) != Some(crate::access::Files::NotOffered)
                && (crate::access::files(c.id).is_some() || !c.keys.iter().any(|k| crate::access::FILE_KEYS.contains(k)));
            let why = if offered { (c.enabled)(s) } else { Some("not available over MCP") };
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
    // file.openAt with the name inspect gave for that number: checked against the folder now (a search may have
    // changed its list since), so a number from an older reply never opens another file. Taken off before the engine.
    // (null is no name; with no file open the engine says so itself.)
    if id == "file.openAt"
        && let Some(name) = params.remove("name").filter(|n| !n.is_null())
        && server.session.doc().is_some()
    {
        let name = name.as_str().ok_or("name: the name inspect gave in `folder`")?;
        let index = count(&params, "index")?.ok_or("index is required")?;
        // A name listed with a replacement character (one that isn't UTF-8, or that holds one) doesn't tell its file
        // from another listed alike, then or since: it can't check the index.
        if name.contains('\u{FFFD}') {
            return Err(format!(
                "file.openAt: {name} can't check number {index} (one that isn't UTF-8, or that holds one, lists alike with others); give the index alone"
            ));
        }
        let root = server.access.read_root();
        let now = server.session.folder().get(index).map(|p| listed(p, root));
        if now.as_deref() != Some(name) {
            return Err(match now {
                Some(now) => format!("file.openAt: number {index} is {now}, not {name}; inspect again"),
                None => format!("file.openAt: the folder holds {} files, so none is number {index}; inspect again", server.session.folder().len()),
            });
        }
    }
    let kind = match crate::access::files(id) {
        Some(Files::Read) => Kind::Read,
        Some(Files::Write) => Kind::Write,
        Some(Files::Stitch) => {
            // Each frame read, and the panorama written, within the roots; anything but a list of strings left to the
            // command, which refuses it.
            if let Some(Value::Array(list)) = params.get("paths") {
                let mut resolved = Vec::with_capacity(list.len());
                for v in list {
                    match v {
                        Value::String(p) if !p.is_empty() => {
                            let r = server.access.check(&PathBuf::from(p), Kind::Read)?;
                            resolved.push(Value::String(r.to_str().ok_or_else(|| format!("{} is not valid UTF-8", r.display()))?.to_owned()));
                        }
                        other => resolved.push(other.clone()),
                    }
                }
                params.insert("paths".into(), Value::Array(resolved));
            }
            Kind::Write
        }
        Some(Files::SaveAnalysis) => {
            if params.get("path").is_none_or(Value::is_null) {
                // Beside the open thermogram: that folder must be in the write root too.
                if let Some(doc) = server.session.doc() {
                    let side = planck_engine::analysis::sidecar_path(&doc.path);
                    // Outside the write root, or its folder gone since the file opened, said as such; any other
                    // refusal (a link, a folder) as it is.
                    server.access.check(&side, Kind::Write).map_err(|e| {
                        if e == server.access.refusal(&side, Kind::Write) {
                            format!(
                                "the analysis beside {} can't be written there: its folder is outside the folder this server may write, or gone ({}); give a path inside it",
                                planck_engine::file_name(&doc.path),
                                server.access.write_root().display()
                            )
                        } else {
                            e
                        }
                    })?;
                }
                return Ok(params);
            }
            Kind::Write
        }
        Some(Files::NotOffered) => return Err(format!("{id} is not available over MCP")),
        None if spec.keys.iter().any(|k| crate::access::FILE_KEYS.contains(k)) => return Err(format!("{id} is not available over MCP")),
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

/// Whether work a command waits for is running: a folder search (or an open), stitching or the parallax fit. Thumbnails, which
/// `Session::poll` also reports, are not waited for (the MCP server asks for none, but a session may hold some).
fn busy(s: &Session) -> bool {
    s.searching().is_some() || s.stitching() || matches!(s.fit_status(), planck_engine::FitStatus::Running)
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
    // What the session says while stitching runs (an open failing, a search ending) is held: stitching that ends in
    // a later poll would write over it, its own news kept apart (`take_stitch_news`). An error is held first.
    let mut held = String::new();
    let running = loop {
        if s.stitching() && !s.status.is_empty() && (held.is_empty() || s.status.starts_with("error: ")) {
            held = std::mem::take(&mut s.status);
        }
        s.poll();
        if !busy(s) {
            break false;
        }
        if Instant::now() >= deadline {
            break true;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    // Back, unless something said since is not the stitching's (and so the later word).
    if !held.is_empty() && (s.status.is_empty() || s.stitch_news() == Some(s.status.as_str()) || held.starts_with("error: ")) {
        s.status = held;
    }
    running
}

fn run_command(server: &mut Server, args: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let id = string(args, "id")?.ok_or("id is required")?;
    let params = match args.get("params") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(m)) => m.clone(),
        Some(v) => return Err(format!("params: a JSON object, not {v}")),
    };
    // Checked against the file open now: `call` took in finished work before this runs.
    let params = admit(server, id, params)?;
    let wait = server.wait;
    let s = &mut server.session;
    // Browsing: the direction it goes (the one list of the commands that browse).
    let delta = match id {
        "file.next" => Some(1),
        "file.previous" => Some(-1),
        _ => None,
    };
    // Work still running from earlier calls may finish during this one. Only a search or an open sets the status
    // (a fit never does). Whether it still runs once the command has run is what counts: a command may cancel it
    // (file.stopSearch, an open of another file) or leave it (file.openAt of the file shown). A browse keeps only a
    // search the same way, whose news is its own. An open started by the command looks like one running before it,
    // so an opening command counts an open (not a search) as its own. (Only these start background reads: the
    // opens and the browses, `Session::start_open` and `Session::step`.)
    let before = s.searching();
    let opens = matches!(id, "file.open" | "file.openAt");
    let generation = s.generation();
    // Stitching running before the command is earlier work too: what it says when it ends is its own news (its
    // panorama written, or not), never this command's result. (News of stitching that ended before was told by
    // `call`.)
    s.take_stitch_news();
    let stitching_before = s.stitching();
    let result = s.run(id, &Value::Object(params));
    // A file still being read and dropped by this command, seen once it has run: said, as the open file doesn't
    // change to tell it (a browse goes from the file shown, file.openAt of the file shown keeps it). file.stopSearch
    // says so itself.
    // A folder search ended by this command is said too: the agent may be waiting for what it finds.
    let after = s.searching();
    let dropped = match before {
        _ if id == "file.stopSearch" => None,
        // An open that ended without another file opened in its place (a file opened by this command is told by the
        // open-file note; a choice that replaces the read waiting is documented as replacing it).
        // (file.close changes the generation, opening nothing.)
        Some(0) if after != Some(0) && (s.generation() == generation || id == "file.close") => Some(if delta.is_some() {
            "the file still being opened was dropped: browsing goes from the file shown"
        } else {
            "the file still being opened was dropped"
        }),
        Some(d) if d != 0 && after != Some(d) && delta != Some(d) => Some("the folder search still running from an earlier call was stopped"),
        _ => None,
    }
    .map(str::to_owned);
    let mut message = match result {
        Ok(m) => m,
        Err(e) => return Err(failed(s, &format!("{id}: {e}"), dropped)),
    };
    let earlier_running = delta.is_none() && before.is_some() && s.searching() == before && !(opens && before == Some(0));
    // One deadline for the whole call, a search continued past its limit included.
    let deadline = Instant::now() + wait;
    // Browsing waits for the search alone first (a fit still running must not hold up a paused search going on),
    // then for the rest.
    let mut running = if delta.is_some() { settle_search(s, deadline) } else { settle(s, deadline) };
    let mut paused = false;
    if let Some(delta) = delta {
        // As `planck-cli run`: a folder search that paused at its limit goes on, as pressing again would. The
        // search's own state decides (not other work, such as the fit, which may still run).
        while s.searching().is_none() && !browsed(s, generation) && s.search_paused(delta) && !s.status.starts_with("error: ") {
            // A search is started only with time left to wait for some of it.
            if Instant::now() + MIN_STEP >= deadline {
                paused = true;
                break;
            }
            if let Err(e) = s.step(delta) {
                return Err(failed(s, &format!("{id}: {e}"), dropped));
            }
            // Whether it ended is the loop's condition (`searching`); what still runs is settled below.
            settle_search(s, deadline);
        }
        running = settle(s, deadline);
    }
    // What the session said, taken (so the next call doesn't pass it on again).
    let mut status = std::mem::take(&mut s.status);
    let mut notes: Vec<String> = dropped.into_iter().collect();
    // What stitching that ended during the call said: an earlier call's news, or (stitching this command started,
    // `stitch.run`) this command's own result, kept apart from what an earlier search said.
    let own_stitch = match s.take_stitch_news() {
        Some(news) => {
            if status == news {
                status.clear();
            }
            if stitching_before {
                notes.push(said("from stitching started earlier", &news));
                None
            } else {
                Some(news)
            }
        }
        None => None,
    };
    if earlier_running && !status.is_empty() {
        // The command ran (`run` returned); this is the earlier work's news, told as such.
        notes.push(said("from background work started earlier", &status));
        status.clear();
    }
    if running {
        notes.push(
            "background work is still running; it goes on between calls (run_command file.stopSearch stops a search, stitch.stop stitching)"
                .to_owned(),
        );
    }
    if let Some(own) = own_stitch {
        // An error comes first, whichever said it (the reply fails on it).
        status = if status.is_empty() {
            own
        } else if status.starts_with("error: ") {
            format!("{status}\n{own}")
        } else {
            format!("{own}\n{status}")
        };
    }
    let reply = |first: String, notes: Vec<String>| [first].into_iter().chain(notes).collect::<Vec<_>>().join("\n");
    if let Some(e) = status.strip_prefix("error: ") {
        return Err(reply(format!("{id}: {e}"), notes));
    }
    // Browsing that hasn't opened another file fails, as in `planck-cli run`: what the agent does next would act on
    // the file it meant to leave. It says whether the search ended, paused or still runs.
    if delta.is_some() && !browsed(s, generation) {
        let why = if s.searching().is_some() {
            "the search is still running and has opened nothing yet (file.stopSearch stops it)".to_owned()
        } else if paused {
            format!("the search paused at its limit without finding a thermogram yet; run {id} again to go on")
        } else if !status.is_empty() {
            status
        } else if !message.is_empty() {
            message
        } else {
            "no other thermogram was opened".to_owned()
        };
        return Err(reply(format!("{id}: {why}; this browse opened nothing"), notes));
    }
    if message.is_empty() {
        message = status;
    } else if !status.is_empty() {
        message = format!("{message}\n{status}");
    }
    if message.is_empty() {
        // Nothing said: done, or (an open going on in the background) started.
        // Its own: work that wasn't running before, or (an open) the read it chose, which replaces one running.
        let started = after.is_some() && (after != before || (opens && after == Some(0))) && s.searching().is_some();
        message = if started { "started" } else { "done" }.to_owned();
    }
    Ok(vec![text(&reply(message, notes))])
}

/// Whether another file opened since `generation`, and not as the panorama stitching opened (in place of a browse
/// that found nothing).
fn browsed(s: &Session, generation: u64) -> bool {
    s.generation() != generation && s.stitch_opened() != Some(s.generation())
}

/// A command's failure before its wait ended, with what the session said meanwhile and the note of a dropped open:
/// taken, so the next call doesn't pass it on again.
fn failed(s: &mut Session, first: &str, dropped: Option<String>) -> String {
    let left = std::mem::take(&mut s.status);
    // Not repeated when it is the failure `first` already gives (`id: error`).
    let said = left.strip_prefix("error: ").unwrap_or(&left);
    let left = (!left.is_empty() && !(!said.is_empty() && first.ends_with(&format!(": {said}")))).then(|| format!("planck also said: {left}"));
    let running = busy(s).then(|| {
        "background work is still running; it goes on between calls (run_command file.stopSearch stops a search, stitch.stop stitching)".to_owned()
    });
    [first.to_owned()].into_iter().chain(left).chain(dropped).chain(running).collect::<Vec<_>>().join("\n")
}

fn doc(s: &Session) -> Result<&planck_engine::Doc, String> {
    s.doc().ok_or_else(|| "no file is open: run_command file.open {\"path\": …} first".to_owned())
}

/// A file as `inspect` names it: from the read root, as text (a name that isn't UTF-8 shown with replacement
/// characters; its number still picks it).
fn listed(p: &std::path::Path, root: &std::path::Path) -> String {
    p.strip_prefix(root).unwrap_or(p).to_string_lossy().into_owned()
}

/// The most of a folder's files `inspect` lists (around the open one), so a reply stays a reasonable size.
const FOLDER_LISTED: usize = 1000;

fn inspect(s: &Session, server_root: &std::path::Path) -> Result<Vec<Value>, String> {
    let d = doc(s)?;
    let t = &d.t;
    let readings = s.readings();
    let sizes = s.sizes();
    let provenances = s.provenances();
    let at_risk = s.risk_shares();
    let measurements: Vec<Value> = d
        .measurements
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let (reading, uncertainty) = readings.get(i).cloned().unwrap_or((None, None));
            // As the camera stored it, as the saved analysis tells (one moved or renamed here is one's own).
            let camera = t.measurements.iter().any(|f| f.shape == m.shape && f.display_label() == m.display_label());
            // Its own parameters (null: the image's), which its reading and uncertainty are worked out with.
            // And the parameters it is read with, each with where it comes from.
            json!({ "index": i, "name": m.display_label(), "shape": m.shape, "camera": camera, "parameters": m.parameters,
                    "read_with": provenances.get(i).cloned().flatten(), "celsius": reading, "uncertainty": uncertainty,
                    // Its length (m) or area (m²) on the object, or the width of the pixel under a spot (null without a scale).
                    "size": sizes.get(i).map_or(Value::Null, planck_engine::size::size_json),
                    // The share of its pixels at risk of mould or condensation, % (null without the inside climate).
                    "at_risk": at_risk.get(i).copied().flatten() })
        })
        .collect();
    // The differences between them, like the measurements export, but each side by its position (as the commands
    // take it) and statistic, with the label the viewer shows, and the value in kelvin (null where a side reads none).
    let differences: Vec<Value> = s
        .differences()
        .iter()
        .enumerate()
        .map(|(i, (diff, kelvin))| {
            json!({ "index": i, "label": diff.label(&d.measurements), "a": diff.a.index, "ofA": diff.a.stat.id(),
                "b": diff.b.index, "ofB": diff.b.stat.id(), "kelvin": kelvin })
        })
        .collect();
    // The formulas, each with its text as the viewer shows it and its value, temperatures counted in `formula_unit`
    // (the unit shown; null where it has none).
    let formulas: Vec<Value> =
        s.formulas().into_iter().enumerate().map(|(i, f)| json!({ "index": i, "name": f.name, "formula": f.text, "value": f.value })).collect();
    // The alarm thresholds as saved (limits in °C, or in `on`'s unit), each with its verdict on every measurement.
    let thresholds = planck_engine::thresholds::export_json(&s.alarms());
    let v = s.view();
    let from_root = |p: &std::path::Path| listed(p, server_root);
    let index = s.folder().iter().position(|p| *p == d.path);
    let from = index.unwrap_or(0).saturating_sub(FOLDER_LISTED / 2).min(s.folder().len().saturating_sub(FOLDER_LISTED));
    let folder: Vec<_> = s.folder().iter().skip(from).take(FOLDER_LISTED).collect();
    pretty(&json!({
        // Named from the read root, as the folder's files.
        "file": from_root(&d.path),
        // The folder's thermograms as file.openAt numbers them (from 0), and the open one's place. A large folder is
        // given around the open file (`folder_from`: the number of the first one given; `folder_count`: all).
        "folder": folder.iter().map(|p| from_root(p)).collect::<Vec<_>>(),
        "folder_from": from,
        "folder_count": s.folder().len(),
        "folder_index": index,
        // The parallax fit (photo alignment): its outcome is here, not in the status.
        "fit": match s.fit_status() {
            planck_engine::FitStatus::NotNeeded => json!({ "state": "not needed" }),
            planck_engine::FitStatus::Running => json!({ "state": "running" }),
            planck_engine::FitStatus::Done(_) => json!({ "state": "done" }),
            planck_engine::FitStatus::Failed(e) => json!({ "state": "failed", "error": e }),
        },
        "format": t.format,
        "width": t.width(),
        "height": t.height(),
        "radiometric": t.is_radiometric(),
        "stats_celsius": s.picture_stats(),
        "visible_photo": t.visible.as_ref().map(|p| (p.width(), p.height())),
        "metadata": t.metadata,
        // The whole view, as the engine keeps it, so a setting added there shows here without a change; the breaks
        // between flat colours are kept apart from it.
        "view": v,
        "breaks_celsius": s.breaks(),
        // Placed by hand (they stay when the range changes), or even across it.
        "breaks_placed": s.breaks_placed(),
        // The photo's alignment is kept with the analysis (the file stores how its photo lies on the thermal image, or,
        // for a testo 883 or 881, planck assumes it).
        "alignment_stored": d.stored_geometry.is_some(),
        "measurements": measurements,
        "differences": differences,
        "formulas": formulas,
        "formula_unit": planck_engine::stats::unit_name(v.unit),
        "thresholds": thresholds,
        // The measurements' scale: the field of view and object distance (each from the file, a parameter or by
        // hand) and the pixel's width on the object, metres; or why there is none.
        "size": s.scale().map_or(Value::Null, |sc| planck_engine::size::scale_json(&sc, &d.size)),
        // The emissivity mask: each region's name, shape and parameters, as saved.
        "mask": d.mask.iter().map(|m| json!({ "name": m.label, "shape": m.shape, "parameters": m.parameters })).collect::<Vec<_>>(),
        // A panorama's frames, as its pixels name them (temperature_at's panorama_frame); null for another image, or a
        // panorama whose TIFF doesn't keep which frame measured each pixel.
        "panorama_frames": t.panorama_frames().map(planck_thermogram::stitch::PanoramaFrames::names),
        // Notes about the image, and the report page's layout as saved (null: the built-in one).
        "notes": d.notes,
        "report": d.report.as_ref().map_or(Value::Null, planck_engine::report::Layout::to_json),
        // The emissivity image: what it gives, without its values (one per pixel; the saved analysis holds them).
        "emissivity_image": d.emissivity.as_ref().map_or(Value::Null, |e| {
            let range = e.image.range();
            json!({ "name": e.name, "width": e.image.width, "height": e.image.height, "pixels": e.image.given(),
                    "min": range.map(|r| r.0), "max": range.map(|r| r.1) })
        }),
        // The inside climate given by hand or taken from a sensor log (`from`, null by hand) (°C, %), its dew point
        // (°C, null below the formula's range), the outside temperature, the minimum fRsi and when a surface is at
        // risk.
        "climate": s.building().map_or(Value::Null, |b| planck_engine::climate::inspect_json(&b, s.risk_shown(), s.climate_from())),
        // The sensor log files take their climate from (its file, columns, settings, readings and their span).
        // Its file named from the read root, as the open file is.
        "sensorLog": s.sensor_log_info().map_or(Value::Null, |l| {
            let mut v = l.to_json();
            if let (Some(p), Some(o)) = (&l.path, v.as_object_mut()) {
                o.insert("path".to_owned(), json!(from_root(p)));
            }
            v
        }),
        // The comparison its analysis keeps (compare.keep), open or not: the file it names (from the read root, as
        // the others), how it lies over the file shown and whether the difference shows; `null` without one.
        "kept_comparison": s.kept_pair().map_or(Value::Null, |p| json!({
            // From the read root when it lies there; else as the analysis names it (nothing outside the root told).
            "file": s.kept_pair_path().and_then(|path| path.strip_prefix(server_root).ok().filter(|r| r.components().all(|c| matches!(c, std::path::Component::Normal(_)))).map(|r| r.to_string_lossy().into_owned())).unwrap_or_else(|| p.file.clone()),
            "registration": p.registration.map_or(Value::Null, |t| json!({ "dx": t.dx, "dy": t.dy, "angle": t.angle_deg, "scale": t.scale })),
            "difference": p.difference,
            "open": s.comparison_kept(),
        })),
        // The file compared with it (compare.open), named from the read root: its statistics and its measurements'
        // readings, read with its own sidecar. `null` without one.
        "compared": s.compared().and_then(|c| c.doc().map(|cd| (c, cd))).map_or(Value::Null, |(c, cd)| {
            let readings = c.readings();
            json!({
                "file": from_root(&cd.path),
                "stats": c.picture_stats(),
                "measurements": cd.measurements.iter().enumerate().map(|(i, m)| json!({
                    "name": m.display_label(),
                    "reading": readings.get(i).and_then(|r| r.0),
                })).collect::<Vec<_>>(),
                // How it lies over the file shown (compare.register or compare.registration; null: as it is), and
                // it less the file shown there, kelvin: while shown (compare.difference) or once worked out (saved);
                // inspecting alone doesn't work out a whole image's.
                "registration": s.registration(),
                "difference": if s.showing_difference() { s.compared_difference() } else { s.worked_out_difference() }
                    .and_then(|d| d.stats),
                // The file shown's measurements read on it through the registration, and their change (it less the
                // file shown, kelvin); and whether the pair is kept with the analysis (compare.keep).
                "shown_measurements": shown_on_compared(s),
                "kept": s.comparison_kept(),
            })
        }),
    }))
}

/// The file shown's measurements as read on the file compared: each name, its reading there and the change from its
/// reading on the file shown.
fn shown_on_compared(s: &Session) -> Vec<Value> {
    let (Some(doc), Some(on)) = (s.doc(), s.compared_readings()) else { return Vec::new() };
    let readings = s.readings();
    doc.measurements
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let (before, after) = (readings.get(i).and_then(|r| r.0), on.get(i).copied().flatten());
            json!({
                "name": m.display_label(),
                "reading": after,
                "change": before.zip(after).map_or(Value::Null, |(b, a)| Value::Object(planck_engine::pair::change(&b, &a))),
            })
        })
        .collect()
}

fn temperature_at(s: &Session, args: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let (x, y) = (count(args, "x")?.ok_or("x is required")?, count(args, "y")?.ok_or("y is required")?);
    let d = doc(s)?;
    let t = &d.t;
    if x >= t.width() || y >= t.height() {
        return Err(format!("pixel ({x}, {y}) is outside the {}×{} image", t.width(), t.height()));
    }
    // What is shown there: read with a measurement's local parameters inside it.
    let c = s.temperature_at(x, y).ok_or_else(|| format!("no temperature at ({x}, {y})"))?;
    // A local one's even where the image's parameters take none; `null` where the image's do but this pixel's is
    // unknown.
    let budget = match (s.uncertainty_at(x, y), d.propagation.is_some()) {
        (Some(b), _) => Some(Some(b)),
        (None, true) => Some(None),
        (None, false) => None,
    };
    pretty(&json!({ "x": x, "y": y, "celsius": c, "raw": t.raw_at(x, y), "uncertainty": budget,
                    "local_parameters_of": s.local_parameters_at(x, y), "mask": s.mask_at(x, y),
                    "emissivity_image": s.emissivity_image_at(x, y), "surface_humidity": s.surface_humidity_at(x, y), "frsi": s.frsi_at(x, y),
                    "panorama_frame": t.panorama_frame_at(x, y) }))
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
    // Cut short past the most samples a profile takes (as the viewer says it): the samples are those of its start.
    let complete = doc(s)?.measurements.get(i).and_then(|m| m.shape.path()).is_none_or(|p| planck_thermogram::measure::profile_complete(&p));
    pretty(&json!({ "samples": samples, "complete": complete }))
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

fn view_format(args: &Map<String, Value>) -> Result<(RenderFormat, &'static str), String> {
    match string(args, "format")? {
        None | Some("png") => Ok((RenderFormat::Png, "image/png")),
        Some("jpeg" | "jpg") => Ok((RenderFormat::Jpeg, "image/jpeg")),
        Some(f) => Err(format!("format: png or jpeg, not {f:?}")),
    }
}

/// The report page; its errors, as every tool's, are returned for the reply to pass on with the news (`call`).
fn report(s: &mut Session, args: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let (format, mime) = view_format(args)?;
    doc(s)?;
    let bytes = s.report_bytes(format)?;
    Ok(vec![json!({ "type": "image", "data": base64::encode(&bytes), "mimeType": mime })])
}

fn view(s: &mut Session, args: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let (format, mime) = view_format(args)?;
    doc(s)?;
    let bytes = s.render_bytes(format)?;
    Ok(vec![json!({ "type": "image", "data": base64::encode(&bytes), "mimeType": mime })])
}
