//! The MCP server: the protocol, the tools, and the folders an agent may read and write.

use std::path::{Path, PathBuf};

use planck_mcp::access::{self, Kind};
use planck_mcp::{Access, Server};
use serde_json::{Map, Value, json};

// The synthetic scenes the reading crate's tests build.
#[allow(dead_code, reason = "shared with the reading crate's tests, which use more of it")]
#[path = "../../../thermogram/tests/it/fixture.rs"]
mod fixture;

/// A folder of its own per test, removed when the test ends.
struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    let (base, id) = match std::env::var_os("PLANCK_TEST_TMP") {
        Some(base) => (PathBuf::from(base), 0),
        None => (std::env::temp_dir(), std::process::id()),
    };
    let d = base.join(format!("planck-mcp-{id}-{name}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

/// A 16-bit centikelvin PNG thermogram: 20 °C on the left half, 30 °C on the right.
fn thermogram(path: &Path) {
    let ck = |c: f32| ((c + 273.15) * 100.0).round() as u16;
    let img = image::ImageBuffer::<image::Luma<u16>, _>::from_fn(8, 4, |x, _| image::Luma([if x < 4 { ck(20.0) } else { ck(30.0) }]));
    img.save(path).unwrap();
}

/// `root/in/t.png` with `root/out` beside it; the server reads `in` and writes `out`.
fn setup(name: &str) -> (Dir, Server) {
    let d = dir(name);
    std::fs::create_dir_all(d.0.join("in")).unwrap();
    std::fs::create_dir_all(d.0.join("out")).unwrap();
    thermogram(&d.0.join("in/t.png"));
    let server = Server::new(Access::new(&d.0.join("in"), &d.0.join("out")).unwrap());
    (d, server)
}

fn args(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

fn run(s: &mut Server, id: &str, params: Value) -> Result<String, String> {
    let content = s.call_tool("run_command", &args(json!({ "id": id, "params": params })))?;
    Ok(content[0]["text"].as_str().unwrap().to_owned())
}

fn tool_json(s: &mut Server, name: &str, a: Value) -> Value {
    let content = s.call_tool(name, &args(a)).unwrap();
    serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap()
}

#[test]
fn initialize_agrees_on_a_version_and_notifications_get_no_reply() {
    let (_d, mut s) = setup("init");
    let known = s.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}})).unwrap();
    assert_eq!(known["result"]["protocolVersion"], "2025-03-26");
    let unknown = s.handle(&json!({"jsonrpc": "2.0", "id": 2, "method": "initialize", "params": {"protocolVersion": "1999-01-01"}})).unwrap();
    assert_eq!(unknown["result"]["protocolVersion"], planck_mcp::VERSIONS[0]);
    assert!(s.handle(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).is_none());
    let missing = s.handle(&json!({"jsonrpc": "2.0", "id": 3, "method": "no/such"})).unwrap();
    assert!(missing["error"]["code"].is_i64());
    let garbage: Value = serde_json::from_str(&s.handle_line("{not json").unwrap()).unwrap();
    assert!(garbage["error"].is_object());
}

#[test]
fn every_tool_listed_can_be_called_and_has_a_schema() {
    let (_d, mut s) = setup("list");
    let listed = s.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).unwrap();
    let tools = listed["result"]["tools"].as_array().unwrap();
    assert!(!tools.is_empty());
    for t in tools {
        assert_eq!(t["inputSchema"]["type"], "object", "{}", t["name"]);
        let name = t["name"].as_str().unwrap();
        let call = s.handle(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": name, "arguments": {}}})).unwrap();
        // No file is open: a tool may fail, but as a tool error the model reads, not as an unknown tool.
        assert!(call["result"].is_object(), "{name}: {call}");
    }
}

/// A command that reads or writes a file must have its path checked: a new one is refused until it is.
#[test]
fn every_command_that_takes_a_path_is_checked() {
    for c in planck_engine::commands() {
        if c.keys.iter().any(|k| access::FILE_KEYS.contains(k)) {
            assert!(access::files(c.id).is_some(), "{} takes a path the MCP server doesn't check (crates/mcp/src/access.rs)", c.id);
        }
    }
}

/// Analysis projects list files to read and write later, past the roots' checks: not offered, even inside the roots.
#[test]
fn analysis_projects_are_not_offered() {
    let (d, mut s) = setup("projects");
    let inside = d.0.join("p.planck-project.json");
    for (id, params) in [
        ("project.new", json!({ "path": inside })),
        ("project.open", json!({ "path": inside })),
        ("project.add", json!({ "paths": [d.0.join("t.png")] })),
        ("project.remove", json!({ "path": d.0.join("t.png") })),
    ] {
        let e = run(&mut s, id, params).unwrap_err();
        assert!(e.contains("not available over MCP"), "{id}: {e}");
    }
    assert!(!inside.exists());
    // list_commands says so, not a reason that points to another project command.
    let reply = s.call_tool("list_commands", &args(json!({ "filter": "project." }))).unwrap();
    let listed: Vec<Value> = serde_json::from_str(reply[0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(listed.len(), 5, "{listed:?}");
    for c in &listed {
        assert_eq!(c["available"], false, "{c}");
        assert_eq!(c["reason"], "not available over MCP", "{c}");
    }
}

#[test]
fn files_outside_the_read_root_are_refused() {
    let (d, mut s) = setup("read");
    thermogram(&d.0.join("outside.png"));
    for path in [d.0.join("outside.png"), PathBuf::from("../outside.png"), d.0.join("out/../outside.png")] {
        let e = run(&mut s, "file.open", json!({ "path": path })).unwrap_err();
        assert!(e.starts_with(&s.access().refusal(&path, Kind::Read)), "{}: {e}", path.display());
    }
    assert!(s.session().doc().is_none());
    // Inside, by a relative path from the read root.
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    assert!(s.session().doc().is_some());
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_read_root_is_refused() {
    let (d, mut s) = setup("link");
    thermogram(&d.0.join("outside.png"));
    std::os::unix::fs::symlink(d.0.join("outside.png"), d.0.join("in/link.png")).unwrap();
    assert!(run(&mut s, "file.open", json!({ "path": "link.png" })).is_err());
}

#[test]
fn exports_go_to_the_write_root_only() {
    let (d, mut s) = setup("write");
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    run(&mut s, "export.render", json!({ "path": "view.png" })).unwrap();
    assert!(d.0.join("out/view.png").is_file());
    // Not into the read root (a different folder here), nor out of the write root by `..`.
    for path in [d.0.join("in/view.png"), PathBuf::from("../view.png")] {
        assert!(run(&mut s, "export.temperatures", json!({ "path": path })).is_err(), "{}", path.display());
    }
    assert!(!d.0.join("in/view.png").exists() && !d.0.join("view.png").exists());
    // The sidecar goes beside the thermogram, which isn't in the write root; elsewhere it may.
    let e = run(&mut s, "analysis.save", json!({})).unwrap_err();
    assert!(e.contains("beside t.png"), "{e}");
    assert!(!d.0.join("in/t.png.planck.json").exists());
    run(&mut s, "analysis.save", json!({ "path": "t.planck.json" })).unwrap();
    assert!(d.0.join("out/t.planck.json").is_file());
}

#[test]
fn a_sidecar_is_saved_beside_the_thermogram_when_both_roots_are_its_folder() {
    let d = dir("same");
    thermogram(&d.0.join("t.png"));
    let mut s = Server::new(Access::new(&d.0, &d.0).unwrap());
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    run(&mut s, "analysis.save", json!({})).unwrap();
    assert!(d.0.join("t.png.planck.json").is_file());
}

#[test]
fn a_measurement_added_by_command_is_read_by_inspect() {
    let (_d, mut s) = setup("measure");
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    let before = tool_json(&mut s, "inspect", json!({}))["measurements"].as_array().unwrap().len();
    run(&mut s, "measure.add", json!({ "items": [{ "shape": "0,0,8,4", "name": "All" }] })).unwrap();
    let report = tool_json(&mut s, "inspect", json!({}));
    let measurements = report["measurements"].as_array().unwrap();
    assert_eq!(measurements.len(), before + 1);
    let all = measurements.last().unwrap();
    let (lo, hi) = (all["celsius"]["min"].as_f64().unwrap(), all["celsius"]["max"].as_f64().unwrap());
    // Both halves inside the box.
    assert!(lo < 25.0 && hi > 25.0, "{all}");
    let left = tool_json(&mut s, "temperature_at", json!({ "x": 0, "y": 0 }))["celsius"].as_f64().unwrap();
    let right = tool_json(&mut s, "temperature_at", json!({ "x": 7, "y": 0 }))["celsius"].as_f64().unwrap();
    assert!(left < right);
    let h = tool_json(&mut s, "histogram", json!({ "name": "All", "bins": 4 }));
    assert_eq!(h["counts"].as_array().unwrap().iter().map(|c| c.as_u64().unwrap()).sum::<u64>(), 32);
    // A difference between two measurements: the box's maximum less the left half's minimum, as inspect reads them.
    run(&mut s, "measure.add", json!({ "items": [{ "shape": "0,0,4,4", "name": "Left" }] })).unwrap();
    run(&mut s, "measure.addDifference", json!({ "a": "All", "ofA": "max", "b": "Left", "ofB": "min" })).unwrap();
    let report = tool_json(&mut s, "inspect", json!({}));
    let index = |name: &str| report["measurements"].as_array().unwrap().iter().position(|m| m["name"] == name).unwrap();
    let left_lo = report["measurements"][index("Left")]["celsius"]["min"].as_f64().unwrap();
    let differences = report["differences"].as_array().unwrap();
    assert_eq!(differences.len(), 1);
    let diff = &differences[0];
    assert_eq!((diff["a"].as_u64(), diff["ofA"].as_str()), (Some(index("All") as u64), Some("max")), "{diff}");
    assert_eq!((diff["b"].as_u64(), diff["ofB"].as_str()), (Some(index("Left") as u64), Some("min")), "{diff}");
    assert!((diff["kelvin"].as_f64().unwrap() - (hi - left_lo)).abs() < 1e-3, "{diff}: {hi} - {left_lo}");
    // A formula over both, in the unit shown, with its value.
    run(&mut s, "measure.addFormula", json!({ "name": "Span", "formula": "All - Left.min" })).unwrap();
    let report = tool_json(&mut s, "inspect", json!({}));
    assert_eq!(report["formula_unit"], json!(planck_engine::stats::unit_name(planck_engine::View::default().unit)));
    let formulas = report["formulas"].as_array().unwrap();
    assert_eq!(formulas.len(), 1);
    let f = &formulas[0];
    assert_eq!((f["name"].as_str(), f["formula"].as_str()), (Some("Span"), Some("All - Left.min")), "{f}");
    assert!((f["value"].as_f64().unwrap() - (hi - left_lo)).abs() < 1e-3, "{f}: {hi} - {left_lo}");
}

/// Formulas run over MCP: their values follow the unit shown (and inspect says which), they are changed and removed
/// by command, removing one takes those that use it, and one without a value reads null.
#[test]
fn formulas_are_set_by_command_and_read_by_inspect_in_the_unit_shown() {
    let (_d, mut s) = setup("formulas");
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    run(&mut s, "measure.add", json!({ "items": [{ "shape": "0,0,8,4", "name": "All" }, { "shape": "0,0,4,4", "name": "Left" }] })).unwrap();
    run(&mut s, "measure.addFormula", json!({ "name": "Hot", "formula": "All" })).unwrap();
    run(&mut s, "measure.addFormula", json!({ "name": "Twice", "formula": "Hot * 2" })).unwrap();
    run(&mut s, "measure.addFormula", json!({ "name": "Cold", "formula": "Left.min" })).unwrap();
    let value = |s: &mut Server, i: usize| tool_json(s, "inspect", json!({}))["formulas"][i]["value"].clone();
    let unit = |s: &mut Server| tool_json(s, "inspect", json!({}))["formula_unit"].clone();
    let celsius = value(&mut s, 0).as_f64().unwrap();
    let before = unit(&mut s);
    run(&mut s, "view.unit", json!({ "unit": "k" })).unwrap();
    assert_ne!(unit(&mut s), before);
    assert_eq!(unit(&mut s), "kelvin");
    // An absolute temperature moves by the offset between the scales; the formula that uses it follows.
    let kelvin = value(&mut s, 0).as_f64().unwrap();
    assert!((kelvin - celsius - 273.15).abs() < 1e-6, "{kelvin} {celsius}");
    assert!((value(&mut s, 1).as_f64().unwrap() - 2.0 * kelvin).abs() < 1e-6);
    // Changed by command; a division by zero has no value.
    run(&mut s, "measure.setFormula", json!({ "index": 2, "formula": "Left.min / 0" })).unwrap();
    assert!(value(&mut s, 2).is_null());
    // Removing Hot takes Twice, which uses it; removing Left takes Cold.
    let msg = run(&mut s, "measure.removeFormula", json!({ "index": 0, "of": "Hot" })).unwrap();
    assert!(msg.contains("formula that uses it"), "{msg}");
    // The same call again (a reply lost, say) reaches no other formula: Cold is now at 0.
    let e = run(&mut s, "measure.removeFormula", json!({ "index": 0, "of": "Hot" })).unwrap_err();
    assert!(e.contains("Cold") && e.contains("changed"), "{e}");
    let e = run(&mut s, "measure.setFormula", json!({ "index": 0, "of": "Twice", "formula": "1" })).unwrap_err();
    assert!(e.contains("changed"), "{e}");
    let report = tool_json(&mut s, "inspect", json!({}));
    let names: Vec<_> = report["formulas"].as_array().unwrap().iter().map(|f| f["name"].clone()).collect();
    assert_eq!(names, vec![json!("Cold")]);
    run(&mut s, "measure.remove", json!({ "name": "Left" })).unwrap();
    assert!(tool_json(&mut s, "inspect", json!({}))["formulas"].as_array().unwrap().is_empty());
}

#[test]
fn view_returns_the_picture_as_an_image() {
    let (_d, mut s) = setup("view");
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    let content = s.call_tool("view", &Map::new()).unwrap();
    assert_eq!(content[0]["type"], "image");
    assert_eq!(content[0]["mimeType"], "image/png");
    let bytes = decode_base64(content[0]["data"].as_str().unwrap());
    let img = image::load_from_memory(&bytes).unwrap();
    // At least the thermal image's size (the picture may be enlarged, never cut).
    assert!(img.width() >= 8 && img.height() >= 4);
}

#[test]
fn the_roots_must_be_folders() {
    let d = dir("roots");
    thermogram(&d.0.join("t.png"));
    assert!(Access::new(&d.0.join("t.png"), &d.0).is_err());
    assert!(Access::new(&d.0, &d.0.join("missing")).is_err());
    let a = Access::new(&d.0, &d.0).unwrap();
    assert!(a.check(Path::new("new.png"), Kind::Write).is_ok());
    assert!(a.check(Path::new("new.png"), Kind::Read).is_err());
}

/// A folder reached through a link elsewhere (a project opened by another path): a path spelled through that link
/// works once the link is known as another spelling of the root, and only one leading to the root is taken.
#[cfg(unix)]
#[test]
fn a_root_can_also_be_spelled_through_a_link_to_it() {
    let d = dir("spelled");
    std::fs::create_dir_all(d.0.join("real")).unwrap();
    std::fs::create_dir_all(d.0.join("elsewhere")).unwrap();
    std::fs::create_dir_all(d.0.join("other")).unwrap();
    thermogram(&d.0.join("real/t.png"));
    std::os::unix::fs::symlink(d.0.join("real"), d.0.join("elsewhere/alias")).unwrap();
    std::os::unix::fs::symlink(d.0.join("other"), d.0.join("elsewhere/wrong")).unwrap();
    let through = d.0.join("elsewhere/alias/t.png");
    let mut a = Access::new(&d.0.join("real"), &d.0.join("real")).unwrap();
    assert!(a.check(&through, Kind::Read).is_err(), "the link's folder lies off the way to the root");
    // A spelling leading elsewhere, or relative, changes nothing.
    a.also_spelled(Kind::Read, &d.0.join("elsewhere/wrong"));
    a.also_spelled(Kind::Read, Path::new("elsewhere/alias"));
    assert!(a.check(&through, Kind::Read).is_err());
    a.also_spelled(Kind::Read, &d.0.join("elsewhere/alias"));
    let real = std::fs::canonicalize(d.0.join("real/t.png")).unwrap();
    assert_eq!(a.check(&through, Kind::Read).unwrap(), real);
    // For reading only: writing still takes the folder's own spelling.
    assert!(a.check(&d.0.join("elsewhere/alias/new.png"), Kind::Write).is_err());
    a.also_spelled(Kind::Write, &d.0.join("elsewhere/alias"));
    assert!(a.check(&d.0.join("elsewhere/alias/new.png"), Kind::Write).is_ok());
}

fn decode_base64(s: &str) -> Vec<u8> {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let vals: Vec<u32> = s.bytes().filter(|&b| b != b'=').map(|b| A.iter().position(|&a| a == b).unwrap() as u32).collect();
    let mut out = Vec::new();
    for chunk in vals.chunks(4) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, v)| n | (v << (18 - 6 * i)));
        for i in 0..chunk.len().saturating_sub(1) {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    out
}

/// A link in the write root to a file not there yet would have the export write through it, outside the root.
#[cfg(unix)]
#[test]
fn a_dangling_link_in_the_write_root_is_not_written_through() {
    let (d, mut s) = setup("dangling");
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    std::os::unix::fs::symlink(d.0.join("escaped.png"), d.0.join("out/x.png")).unwrap();
    assert!(run(&mut s, "export.render", json!({ "path": "x.png" })).is_err());
    assert!(!d.0.join("escaped.png").exists());
}

/// Browsing the folder, and the analysis read beside a file, stay inside the read root too.
#[cfg(unix)]
#[test]
fn browsing_and_sidecars_never_follow_a_link_out_of_the_read_root() {
    let (d, mut s) = setup("browse");
    thermogram(&d.0.join("outside.png"));
    std::os::unix::fs::symlink(d.0.join("outside.png"), d.0.join("in/u.png")).unwrap();
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    assert!(!s.session().folder().iter().any(|p| p.ends_with("u.png")), "{:?}", s.session().folder());
    assert!(run(&mut s, "file.next", json!({})).is_err());
    assert!(s.session().doc().unwrap().path.ends_with("t.png"));
    // An analysis beside the file that links outside: not applied, and said so.
    std::fs::write(d.0.join("outside.json"), "{}").unwrap();
    std::os::unix::fs::symlink(d.0.join("outside.json"), d.0.join("in/t.png.planck.json")).unwrap();
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    assert!(
        matches!(s.session().sidecar_state(), planck_engine::analysis::SidecarState::Refused(why) if why.contains("outside the folders this session may read")),
        "{:?}",
        s.session().sidecar_state()
    );
    // The same when what it links to isn't there: the reply tells nothing of what exists outside.
    let refused = |s: &mut Server| {
        let said = run(s, "file.open", json!({ "path": "t.png" })).unwrap();
        (said, format!("{:?}", s.session().sidecar_state()))
    };
    let live = refused(&mut s);
    std::fs::remove_file(d.0.join("outside.json")).unwrap();
    assert_eq!(refused(&mut s), live);
}

/// An existing entry that is no plain file (a FIFO, which a write would wait on) is refused for writing.
#[cfg(unix)]
#[test]
fn a_fifo_is_no_place_to_write() {
    let (d, s) = setup("fifo");
    let fifo = d.0.join("out/pipe.csv");
    assert!(std::process::Command::new("mkfifo").arg(&fifo).status().unwrap().success());
    let e = s.access().check(Path::new("pipe.csv"), Kind::Write).unwrap_err();
    assert!(e.contains("not a plain file"), "{e}");
}

/// Whole numbers written as floats are whole numbers; inspect numbers the folder as file.openAt does, and says how
/// the parallax fit stands.
#[test]
fn inspect_gives_the_folder_and_the_fit_and_floats_count() {
    let (d, mut s) = setup("folder");
    thermogram(&d.0.join("in/u.png"));
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    let a = tool_json(&mut s, "temperature_at", json!({ "x": 1, "y": 0 }));
    let b = tool_json(&mut s, "temperature_at", json!({ "x": 1.0, "y": 0.0 }));
    assert_eq!(a, b);
    assert!(s.call_tool("temperature_at", &args(json!({ "x": 1.5, "y": 0 }))).is_err());
    let report = tool_json(&mut s, "inspect", json!({}));
    let folder: Vec<&str> = report["folder"].as_array().unwrap().iter().map(|f| f.as_str().unwrap()).collect();
    let index = report["folder_index"].as_u64().unwrap() as usize;
    assert_eq!(folder[index], "t.png", "{folder:?}");
    // The other one, by the number inspect gave it (its place in the list, from `folder_from`).
    let other = report["folder_from"].as_u64().unwrap() as usize + folder.iter().position(|f| *f == "u.png").unwrap();
    // A name that isn't the one at that number now is refused, and nothing opens.
    let e = run(&mut s, "file.openAt", json!({ "index": other, "name": "t.png" })).unwrap_err();
    assert!(e.contains("inspect again"), "{e}");
    // A null name is no name.
    run(&mut s, "file.openAt", json!({ "index": index, "name": null })).unwrap();
    assert!(s.session().doc().unwrap().path.ends_with("t.png"));
    run(&mut s, "file.openAt", json!({ "index": other, "name": "u.png" })).unwrap();
    assert!(s.session().doc().unwrap().path.ends_with("u.png"));
    // A file with no photo needs no alignment.
    assert_eq!(report["fit"]["state"], "not needed", "{}", report["fit"]);
    assert_eq!(report["folder_count"].as_u64(), Some(folder.len() as u64));
}

#[test]
fn a_null_id_is_invalid_and_runs_nothing() {
    let (_d, mut s) = setup("null-id");
    let reply = s
        .handle(&json!({"jsonrpc": "2.0", "id": null, "method": "tools/call", "params": {"name": "run_command", "arguments": {"id": "file.open", "params": {"path": "t.png"}}}}))
        .unwrap();
    assert!(reply["error"].is_object());
    assert!(s.session().doc().is_none());
}

#[test]
fn ids_are_strings_or_numbers_and_responses_get_no_reply() {
    let (_d, mut s) = setup("ids");
    for id in [json!({ "a": 1 }), json!([1]), json!(true)] {
        let reply = s.handle(&json!({"jsonrpc": "2.0", "id": id, "method": "ping"})).unwrap();
        assert!(reply["error"].is_object(), "{reply}");
    }
    assert!(s.handle(&json!({"jsonrpc": "2.0", "id": 7, "result": {}})).is_none());
    assert!(s.handle(&json!({"jsonrpc": "2.0", "id": 7, "error": { "code": 1, "message": "x" }})).is_none());
}

#[test]
fn an_empty_path_or_a_folder_is_refused_as_such() {
    let (_d, mut s) = setup("empty-path");
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    let e = run(&mut s, "export.render", json!({ "path": "" })).unwrap_err();
    assert!(e.contains("required"), "{e}");
    let e = run(&mut s, "export.render", json!({ "path": "." })).unwrap_err();
    assert!(e.contains("is a folder"), "{e}");
}

/// What a command changes about the view, the agent can read back.
#[test]
fn inspect_shows_view_settings_set_by_command() {
    let (_d, mut s) = setup("view-state");
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    let before = tool_json(&mut s, "inspect", json!({}))["view"].clone();
    assert!(before["isotherm"].is_null(), "{before}");
    run(&mut s, "scale.isotherm", json!({ "on": true, "from": 22.0, "to": 28.0 })).unwrap();
    run(&mut s, "scale.transparent", json!({ "below": 21.0 })).unwrap();
    let after = tool_json(&mut s, "inspect", json!({}))["view"].clone();
    assert_eq!(after["isotherm"]["from"], 22.0, "{after}");
    assert_eq!(after["below"], 21.0, "{after}");
}

/// A write replaces the name it is given: a link there is refused even when it points inside the write root, and
/// so is a link where the analysis beside a thermogram would go.
#[cfg(unix)]
#[test]
fn a_link_is_never_a_place_to_write() {
    let d = dir("write-link");
    thermogram(&d.0.join("t.png"));
    std::fs::write(d.0.join("real.csv"), "x").unwrap();
    std::os::unix::fs::symlink(d.0.join("real.csv"), d.0.join("alias.csv")).unwrap();
    std::fs::write(d.0.join("a.json"), "{}").unwrap();
    std::os::unix::fs::symlink(d.0.join("a.json"), d.0.join("t.png.planck.json")).unwrap();
    let mut s = Server::new(Access::new(&d.0, &d.0).unwrap());
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    let e = run(&mut s, "export.temperatures", json!({ "path": "alias.csv" })).unwrap_err();
    assert!(e.contains("is a link"), "{e}");
    // A trailing `/` or `/.` names a folder: refused as such, before any link is looked at.
    for path in ["alias.csv/", "alias.csv/.", "new.csv/."] {
        let e = run(&mut s, "export.temperatures", json!({ "path": path })).unwrap_err();
        assert!(e.contains("is a folder"), "{path}: {e}");
    }
    assert!(!d.0.join("new.csv").exists());
    let e = run(&mut s, "analysis.save", json!({ "replace": true })).unwrap_err();
    assert!(e.contains("is a link"), "{e}");
    assert_eq!(std::fs::read_to_string(d.0.join("real.csv")).unwrap(), "x");
    assert_eq!(std::fs::read_to_string(d.0.join("a.json")).unwrap(), "{}");
    assert!(std::fs::symlink_metadata(d.0.join("t.png.planck.json")).unwrap().file_type().is_symlink());
}

/// Browsing fails unless another file opened, with the engine's own reason when the folder has none.
#[test]
fn browsing_past_the_last_file_says_so() {
    let (d, mut s) = setup("browse-end");
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    let e = run(&mut s, "file.next", json!({})).unwrap_err();
    // The session's own reason, as a session browsing alone gives it, not a generic one.
    let mut alone = planck_engine::Session::default();
    // Under the same read root, so both see the same files.
    let access = s.access().clone();
    alone.set_read_guard(Some(std::sync::Arc::new(move |p: &Path| access.check(p, Kind::Read).is_ok())));
    alone.open(&d.0.join("in/t.png"), true).unwrap();
    alone.status.clear();
    alone.step(1).unwrap();
    settle_alone(&mut alone);
    assert!(!alone.status.is_empty() && e.contains(&alone.status), "{e} / {}", alone.status);
    assert!(s.session().doc().unwrap().path.ends_with("t.png"));
}

/// A search that stops at its limit of files that fail to open goes on by itself within the call, as pressing Next
/// again would, and reaches the thermogram beyond them.
#[test]
fn browsing_goes_on_past_the_search_limit() {
    let (d, mut s) = setup("browse-limit");
    let valid = std::fs::read(d.0.join("in/t.png")).unwrap();
    // a.png, then 30 files cut short after the header (they look like thermograms, then fail to open), then t.png.
    std::fs::write(d.0.join("in/a.png"), &valid).unwrap();
    for i in 0..30 {
        std::fs::write(d.0.join(format!("in/m{i:02}.png")), &valid[..valid.len() / 2]).unwrap();
    }
    // The premise: one search alone stops at its limit there, without reaching t.png.
    let mut alone = planck_engine::Session::default();
    alone.open(&d.0.join("in/a.png"), true).unwrap();
    alone.step(1).unwrap();
    settle_alone(&mut alone);
    assert!(alone.search_paused(1), "{}", alone.status);
    run(&mut s, "file.open", json!({ "path": "a.png" })).unwrap();
    let said = run(&mut s, "file.next", json!({})).unwrap();
    let now = &s.session().doc().unwrap().path;
    assert!(now.ends_with("t.png"), "{said}: {}", now.display());
}

/// A plain session's folder search finished, or the test fails after 30 s (rather than hang).
fn settle_alone(s: &mut planck_engine::Session) {
    let start = std::time::Instant::now();
    while s.searching().is_some() {
        assert!(start.elapsed() < std::time::Duration::from_secs(30), "the folder search never ended");
        s.poll();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// A path outside its root and one that isn't there are refused alike: the reply says nothing of what exists
/// outside the roots.
#[test]
fn missing_and_outside_are_refused_alike() {
    let (d, mut s) = setup("alike");
    thermogram(&d.0.join("outside.png"));
    let refusal = |s: &mut Server, id: &str, path: &str| {
        let e = run(s, id, json!({ "path": path })).unwrap_err();
        e.replace(path, "PATH")
    };
    assert_eq!(refusal(&mut s, "file.open", "../outside.png"), refusal(&mut s, "file.open", "../missing.png"));
    // Out and back in through a folder outside: refused whether that folder exists (`out`) or not.
    assert_eq!(refusal(&mut s, "file.open", "../out/../in/t.png"), refusal(&mut s, "file.open", "../nowhere/../in/t.png"));
    // Down and back up inside the root is still inside, also as an absolute path that may spell the root otherwise
    // (the test folder as given, `/var/…` on macOS, against the root resolved, `/private/var/…`).
    std::fs::create_dir_all(d.0.join("in/sub")).unwrap();
    run(&mut s, "file.open", json!({ "path": "sub/../t.png" })).unwrap();
    run(&mut s, "file.open", json!({ "path": d.0.join("in/sub/../t.png") })).unwrap();
    // `..` right after the filesystem's root stays there, as the system reads it.
    #[cfg(unix)]
    run(&mut s, "file.open", json!({ "path": format!("/..{}", d.0.join("in/t.png").display()) })).unwrap();
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    assert_eq!(refusal(&mut s, "export.render", "../in/x.png"), refusal(&mut s, "export.render", "../nowhere/x.png"));
}

/// Every reply says which file is open whenever that changed since the previous reply, and only then.
#[test]
fn replies_say_when_the_open_file_changed() {
    let (d, mut s) = setup("told");
    std::fs::copy(d.0.join("in/t.png"), d.0.join("in/u.png")).unwrap();
    let opened = s.call_tool("run_command", &args(json!({ "id": "file.open", "params": { "path": "t.png" } }))).unwrap();
    assert!(opened.iter().any(|c| c["text"].as_str().is_some_and(|t| t.contains("the open file is now t.png"))), "{opened:?}");
    let read = s.call_tool("temperature_at", &args(json!({ "x": 0, "y": 0 }))).unwrap();
    assert!(!read.iter().any(|c| c["text"].as_str().is_some_and(|t| t.contains("the open file is now"))), "{read:?}");
    let moved = s.call_tool("run_command", &args(json!({ "id": "file.next" }))).unwrap();
    assert!(moved.iter().any(|c| c["text"].as_str().is_some_and(|t| t.contains("the open file is now u.png"))), "{moved:?}");
    // At the end of the folder: refused, the file unchanged, and no note.
    let e = s.call_tool("run_command", &args(json!({ "id": "file.next" }))).unwrap_err();
    assert!(e.contains("this browse opened nothing") && !e.contains("the open file is now"), "{e}");
}

/// A link out of the root followed by `..` can't come back in and so can't tell what exists outside; climbing out by
/// `..` and straight back in by name stays inside and works.
#[cfg(unix)]
#[test]
fn a_link_out_then_back_tells_nothing() {
    let (d, mut s) = setup("link-back");
    std::fs::create_dir_all(d.0.join("other")).unwrap();
    std::fs::create_dir_all(d.0.join("x")).unwrap();
    std::fs::create_dir_all(d.0.join("in/sub")).unwrap();
    std::os::unix::fs::symlink(d.0.join("other"), d.0.join("in/linkout")).unwrap();
    let refusal = |s: &mut Server, path: &str| run(s, "file.open", json!({ "path": path })).unwrap_err().replace(path, "PATH");
    assert_eq!(refusal(&mut s, "sub/../linkout/../x/../in/t.png"), refusal(&mut s, "sub/../linkout/../nowhere/../in/t.png"));
    run(&mut s, "file.open", json!({ "path": "../in/t.png" })).unwrap();
    // `..` only out of a folder, as the system has it.
    assert!(run(&mut s, "file.open", json!({ "path": "t.png/../t.png" })).is_err());
    // A trailing `/` after a file names a folder.
    assert!(run(&mut s, "file.open", json!({ "path": "t.png/" })).is_err());
}

/// A root given through a link works in that spelling too, not only in the resolved one.
#[cfg(unix)]
#[test]
fn a_root_given_through_a_link_works_in_that_spelling() {
    let d = dir("root-link");
    // The link lies off the way to the root (as `~/thermo` → `/Volumes/Ext/thermo`), not beside it.
    std::fs::create_dir_all(d.0.join("disk/real/in")).unwrap();
    std::fs::create_dir_all(d.0.join("home")).unwrap();
    thermogram(&d.0.join("disk/real/in/t.png"));
    std::os::unix::fs::symlink(d.0.join("disk/real"), d.0.join("home/alias")).unwrap();
    let mut s = Server::new(Access::new(&d.0.join("home/alias/in"), &d.0.join("home/alias/in")).unwrap());
    run(&mut s, "file.open", json!({ "path": d.0.join("home/alias/in/t.png") })).unwrap();
    run(&mut s, "export.temperatures", json!({ "path": d.0.join("home/alias/in/t.csv") })).unwrap();
    assert!(d.0.join("disk/real/in/t.csv").is_file());
    // A link beside the way to the root (here into the folder above it) is followed where it stands.
    std::os::unix::fs::symlink(d.0.join("disk"), d.0.join("side")).unwrap();
    let side = d.0.canonicalize().unwrap().join("side/real/in/t.png");
    run(&mut s, "file.open", json!({ "path": side })).unwrap();
}

/// A thermogram large enough that reading it outlives a call that doesn't wait.
fn large_thermogram(path: &Path) {
    let img = image::ImageBuffer::<image::Luma<u16>, _>::from_fn(3000, 2000, |x, y| {
        image::Luma([29_000 + ((x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)) % 2000) as u16])
    });
    img.save(path).unwrap();
}

/// Where background work waits (a minute at most) until the test lets it go on.
#[derive(Clone, Default)]
struct Gate(std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>);

impl Gate {
    fn open(&self) {
        *self.0.0.lock().unwrap() = true;
        self.0.1.notify_all();
    }

    fn wait(&self) {
        let (open, changed) = &*self.0;
        let _ = changed.wait_timeout_while(open.lock().unwrap(), std::time::Duration::from_secs(60), |open| !*open).unwrap();
    }
}

/// Whether `path` is read by the background thread `thread` (planck's: "browse", "open", "planck-stitch") and is named
/// `name`.
fn read_by(path: &Path, thread: &str, name: &str) -> bool {
    std::thread::current().name() == Some(thread) && path.file_name().is_some_and(|n| n == name)
}

/// What background work left between calls is told once, in the next reply that finds it, with the file it opened.
#[test]
fn news_from_between_calls_is_told_once() {
    let (d, mut s) = setup("between");
    large_thermogram(&d.0.join("in/big.png"));
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    s.set_wait(std::time::Duration::ZERO);
    // big.png comes first in the folder.
    let said = run(&mut s, "file.openAt", json!({ "index": 0 })).unwrap();
    assert!(said.contains("still running"), "the premise: the read outlives the call: {said}");
    let start = std::time::Instant::now();
    let told = loop {
        assert!(start.elapsed() < std::time::Duration::from_secs(30), "the read never ended");
        let reply = s.call_tool("list_commands", &args(json!({ "filter": "file.next" }))).unwrap();
        let text: Vec<&str> = reply.iter().filter_map(|c| c["text"].as_str()).collect();
        if text.iter().any(|t| t.contains("from background work since the last call")) {
            // First: it was taken in before the tool ran, which then acted on the file it opened.
            assert!(text[0].contains("from background work since the last call"), "{text:?}");
            break text.join("\n");
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert!(told.contains("the open file is now big.png"), "{told}");
    let next = s.call_tool("list_commands", &args(json!({ "filter": "file.next" }))).unwrap();
    assert!(
        !next.iter().any(|c| c["text"].as_str().is_some_and(|t| t.contains("background work") || t.contains("the open file is now"))),
        "{next:?}"
    );
}

/// A browse that drops a file still being read says so (the open file doesn't change to tell it).
#[test]
fn a_browse_dropping_an_open_says_so() {
    let (d, mut s) = setup("dropped");
    large_thermogram(&d.0.join("in/big.png"));
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    s.set_wait(std::time::Duration::ZERO);
    let said = run(&mut s, "file.openAt", json!({ "index": 0 })).unwrap();
    assert!(said.contains("still running"), "the premise: the read outlives the call: {said}");
    // From t.png, the last file: nothing further, and big.png is not opened.
    let e = run(&mut s, "file.next", json!({})).unwrap_err();
    assert!(e.contains("the file still being opened was dropped"), "{e}");
    s.set_wait(std::time::Duration::from_secs(10));
    run(&mut s, "view.palette", json!({ "palette": "turbo" })).ok();
    assert!(s.session().doc().unwrap().path.ends_with("t.png"));
}

/// Closing the file says so, and that a file still being read was dropped with it; nothing is left to close.
#[test]
fn closing_the_file_says_no_file_is_open_and_drops_an_open() {
    let (d, mut s) = setup("close");
    large_thermogram(&d.0.join("in/big.png"));
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    s.set_wait(std::time::Duration::ZERO);
    let said = run(&mut s, "file.openAt", json!({ "index": 0 })).unwrap();
    assert!(said.contains("still running"), "the premise: the read outlives the call: {said}");
    let reply = s.call_tool("run_command", &args(json!({ "id": "file.close", "params": {} }))).unwrap();
    let said: Vec<&str> = reply.iter().filter_map(|c| c["text"].as_str()).collect();
    let said = said.join("\n");
    assert!(said.contains("the file still being opened was dropped"), "{said}");
    assert!(said.contains("no file is open now"), "{said}");
    s.set_wait(std::time::Duration::from_secs(10));
    assert!(s.session().doc().is_none(), "big.png was not opened after all");
    let e = run(&mut s, "file.close", json!({})).unwrap_err();
    assert!(!e.contains("no file is open now"), "told once: {e}");
}

/// A file opened by a call the agent never saw (`planck-cli mcp --open`) is named in the agent's first reply.
#[test]
fn the_first_reply_after_a_file_opened_unseen_names_it() {
    let (_d, mut s) = setup("unseen");
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    let again = s.call_tool("inspect", &Map::new()).unwrap();
    assert!(!again.iter().any(|c| c["text"].as_str().is_some_and(|t| t.contains("the open file is now"))), "{again:?}");
    s.forget_told();
    let first = s.call_tool("inspect", &Map::new()).unwrap();
    assert!(first.iter().any(|c| c["text"].as_str().is_some_and(|t| t.contains("the open file is now t.png"))), "{first:?}");
}

/// "started" is said by the command that started the work, not by one that ran while it went on; and `view` tells
/// what its wait brought before the picture, which shows what that left open.
#[test]
fn work_is_told_in_order_and_owned_by_who_started_it() {
    let (d, mut s) = setup("order");
    large_thermogram(&d.0.join("in/big.png"));
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    s.set_wait(std::time::Duration::ZERO);
    let said = run(&mut s, "file.openAt", json!({ "index": 0 })).unwrap();
    assert!(said.starts_with("started") && said.contains("still running"), "the premise: the read outlives the call: {said}");
    let palette = run(&mut s, "view.palette", json!({ "palette": "turbo" })).unwrap();
    assert!(!palette.starts_with("started") && palette.contains("still running"), "{palette}");
    s.set_wait(std::time::Duration::from_secs(30));
    let view = s.call_tool("view", &Map::new()).unwrap();
    // What the read said (here: not opened, as the palette changed meanwhile) comes before the picture.
    assert!(view[0]["text"].as_str().is_some_and(|t| t.starts_with("from background work") && t.contains("big.png")), "{:?}", &view[..1]);
    assert_eq!(view[1]["type"], "image");
}

/// Choosing the file shown while a folder search from an earlier call runs starts nothing: its reply doesn't say
/// "started".
#[test]
fn choosing_the_file_shown_starts_nothing() {
    let (d, mut s) = setup("shown");
    large_thermogram(&d.0.join("in/zbig.png"));
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    s.set_wait(std::time::Duration::ZERO);
    let e = run(&mut s, "file.next", json!({})).unwrap_err();
    assert!(e.contains("still running"), "the premise: the search outlives the call: {e}");
    let reply = s.call_tool("run_command", &args(json!({ "id": "file.openAt", "params": { "index": 0 } }))).unwrap();
    let texts: Vec<&str> = reply.iter().filter_map(|c| c["text"].as_str()).collect();
    // The premise: the search was still pending, so index 0 is the file shown (no news taken in before the command).
    assert!(!texts.iter().any(|t| t.starts_with("from background work")), "{texts:?}");
    // The command's own result.
    assert!(!texts[0].starts_with("started"), "{texts:?}");
}

/// Stitching started while a folder search from an earlier call runs: its failure is the command's own (an error),
/// not news of the search.
#[test]
fn a_stitch_failing_while_an_earlier_search_runs_fails() {
    let (d, mut s) = setup("stitch-search");
    large_thermogram(&d.0.join("in/zbig.png"));
    // Frames with nothing to match.
    for name in ["a.tif", "b.tif"] {
        let t = planck_thermogram::Thermogram::new(64, 48, vec![20.0; 64 * 48], planck_thermogram::SourceFormat::Tiff).unwrap();
        planck_thermogram::plain::write_tiff(&t, &d.0.join("in").join(name)).unwrap();
    }
    // The search waits at zbig.png until the stitching has read its frames.
    let gate = Gate::default();
    let g = gate.clone();
    s.narrow_reads(move |p| {
        if read_by(p, "browse", "zbig.png") {
            g.wait();
        }
        if read_by(p, "planck-stitch", "b.tif") {
            g.open();
        }
        true
    });
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    s.set_wait(std::time::Duration::ZERO);
    let e = run(&mut s, "file.next", json!({})).unwrap_err();
    assert!(e.contains("still running"), "{e}");
    s.set_wait(std::time::Duration::from_secs(30));
    let e = run(&mut s, "stitch.run", json!({ "paths": ["a.tif", "b.tif"], "path": "p.tif", "fov": 30.0 })).unwrap_err();
    assert!(e.starts_with("stitch.run: ") && e.contains("no two frames could be joined"), "{e}");
    assert!(!e.contains("started earlier: error"), "{e}");
}

/// A wrong argument to `view` is refused before the wait for background work: nothing that wait would bring is in
/// the refusal.
#[test]
fn view_refuses_a_wrong_format_before_waiting() {
    let (d, mut s) = setup("format");
    large_thermogram(&d.0.join("in/big.png"));
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    s.set_wait(std::time::Duration::ZERO);
    let said = run(&mut s, "file.openAt", json!({ "index": 0 })).unwrap();
    assert!(said.contains("still running"), "the premise: the read outlives the call: {said}");
    s.set_wait(std::time::Duration::from_secs(30));
    let e = s.call_tool("view", &args(json!({ "format": "gif" }))).unwrap_err();
    assert!(e.contains("format") && !e.contains("started earlier"), "{e}");
}

/// On Windows a last name with a `:` (a drive, `C:x.csv` relative to drive C; or a data stream, which through a link
/// leads out) can't take a write out of the write root: refused as a path outside is.
#[cfg(windows)]
#[test]
fn a_last_name_with_a_colon_is_refused_on_windows() {
    let (d, s) = setup("drive-name");
    std::fs::create_dir_all(d.0.join("out/sub")).unwrap();
    for name in [r"sub\C:x.csv", "x.csv:stream"] {
        let path = PathBuf::from(name);
        assert_eq!(s.access().check(&path, Kind::Write).unwrap_err(), s.access().refusal(&path, Kind::Write));
    }
}

/// A profile says whether it reaches its end: a short line does, one needing more samples than are taken doesn't.
#[test]
fn a_profile_says_whether_it_is_complete() {
    let (d, mut s) = setup("profile");
    large_thermogram(&d.0.join("in/big.png"));
    run(&mut s, "file.open", json!({ "path": "big.png" })).unwrap();
    run(&mut s, "measure.add", json!({ "items": [{ "shape": "0,0;7,3", "name": "Short" }] })).unwrap();
    // 39 segments across the image: more samples than a profile takes.
    let zigzag: Vec<&str> = (0..40).map(|i| if i % 2 == 0 { "0,0" } else { "2999,0" }).collect();
    run(&mut s, "measure.add", json!({ "items": [{ "shape": zigzag.join(";"), "name": "Long" }] })).unwrap();
    assert_eq!(tool_json(&mut s, "profile", json!({ "name": "Short" }))["complete"], true);
    assert_eq!(tool_json(&mut s, "profile", json!({ "name": "Long" }))["complete"], false);
}

/// A folder larger than inspect lists is given as a window around the open file, numbered as file.openAt takes it,
/// at either end.
#[test]
fn a_large_folder_is_listed_around_the_open_file() {
    let (d, mut s) = setup("window");
    for i in 0..1100 {
        std::fs::copy(d.0.join("in/t.png"), d.0.join(format!("in/f{i:04}.png"))).unwrap();
    }
    for name in ["f0000.png", "t.png", "f0600.png"] {
        run(&mut s, "file.open", json!({ "path": name })).unwrap();
        let report = tool_json(&mut s, "inspect", json!({}));
        let folder: Vec<&str> = report["folder"].as_array().unwrap().iter().map(|f| f.as_str().unwrap()).collect();
        let (from, index, count) =
            (report["folder_from"].as_u64().unwrap(), report["folder_index"].as_u64().unwrap(), report["folder_count"].as_u64().unwrap());
        assert_eq!(count as usize, s.session().folder().len());
        assert!(folder.len() < count as usize, "{name}: the window is smaller than the folder");
        assert_eq!(folder[(index - from) as usize], name);
        assert_eq!(report["file"], name);
        // The first and the last listed, opened by their numbers.
        for (i, listed) in [(0, folder[0]), (folder.len() - 1, folder[folder.len() - 1])] {
            run(&mut s, "file.openAt", json!({ "index": from as usize + i })).unwrap();
            assert!(s.session().doc().unwrap().path.ends_with(listed), "{name}: {listed}");
        }
    }
}

/// A file whose name isn't UTF-8 is listed (as text), and inspect still answers.
#[cfg(target_os = "linux")]
#[test]
fn a_name_that_is_not_utf8_is_listed() {
    use std::os::unix::ffi::OsStrExt;
    let (d, mut s) = setup("not-utf8");
    std::fs::copy(d.0.join("in/t.png"), d.0.join("in").join(std::ffi::OsStr::from_bytes(b"bad-\xff.png"))).unwrap();
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    let report = tool_json(&mut s, "inspect", json!({}));
    assert_eq!(report["folder_count"], 2, "{report}");
    // Listed as text; that text can't check its number (another name may list alike), the number alone opens it.
    let folder: Vec<&str> = report["folder"].as_array().unwrap().iter().map(|f| f.as_str().unwrap()).collect();
    let i = folder.iter().position(|f| f.contains('\u{FFFD}')).unwrap();
    let e = run(&mut s, "file.openAt", json!({ "index": i, "name": folder[i] })).unwrap_err();
    assert!(e.contains("give the index alone"), "{e}");
    assert!(s.session().doc().unwrap().path.ends_with("t.png"), "nothing opened");
    run(&mut s, "file.openAt", json!({ "index": i })).unwrap();
    assert!(s.session().doc().unwrap().path.file_name().unwrap().as_bytes().starts_with(b"bad-"));
}

/// Everything a saved analysis can hold, agents see in `inspect`: each key the analysis reader takes (its lists in
/// `planck_engine::analysis::keys`) is shown there, or said here why not. A new kind of saved data fails this test
/// until `inspect` shows it (AGENTS.md, rule 5).
#[test]
fn inspect_shows_everything_an_analysis_can_hold() {
    use planck_engine::analysis::keys;
    let d = dir("coverage");
    std::fs::create_dir_all(d.0.join("in")).unwrap();
    std::fs::create_dir_all(d.0.join("out")).unwrap();
    let file = d.0.join("in/flir.jpg");
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testfiles/flir_c2.jpg"), &file).unwrap();
    let mut s = Server::new(Access::new(&d.0.join("in"), &d.0.join("out")).unwrap());
    run(&mut s, "file.open", json!({ "path": file })).unwrap();
    // Each optional part in use, so that each of its keys has a place to be found.
    run(&mut s, "measure.add", json!({ "items": [{ "shape": "0,0,4,4", "name": "A" }, { "shape": "1,1", "name": "B" }] })).unwrap();
    run(&mut s, "measure.addDifference", json!({ "a": "A", "ofA": "max", "b": "B", "ofB": "max" })).unwrap();
    run(&mut s, "measure.setParameters", json!({ "name": "A", "emissivity": 0.9, "reflected": 25, "distance": 2 })).unwrap();
    run(&mut s, "measure.addFormula", json!({ "name": "Spread", "formula": "A - B" })).unwrap();
    run(&mut s, "measure.addThreshold", json!({ "name": "Hot", "above": 60, "only": ["A"] })).unwrap();
    run(&mut s, "measure.addThreshold", json!({ "name": "Cold", "below": 5, "of": "mean" })).unwrap();
    run(&mut s, "size.set", json!({ "fov": 30 })).unwrap();
    // The climate from a sensor log around the file's capture time, so that it names where it came from.
    let captured = planck_thermogram::Thermogram::from_bytes(&std::fs::read(&file).unwrap()).unwrap().metadata.captured.unwrap().timestamp();
    std::fs::write(d.0.join("in/log.csv"), format!("t,in,rh,out\n{},20,50,0\n{},20,50,0\n", captured - 300, captured + 300)).unwrap();
    run(&mut s, "climate.loadLog", json!({ "path": "log.csv", "time": 1, "air": 2, "humidity": 3, "outside": 4 })).unwrap();
    assert!(s.session().climate_from().is_some(), "the premise: the climate taken from the log");
    run(&mut s, "measure.addThreshold", json!({ "name": "Mould", "below": 0.7, "on": "frsi" })).unwrap();
    run(&mut s, "risk.set", json!({ "humidity": 75, "frsi": 0.7, "show": true })).unwrap();
    run(&mut s, "mask.add", json!({ "items": [{ "shape": "2,2,4,4", "name": "Glass", "parameters": { "emissivity": 0.5 } }] })).unwrap();
    run(&mut s, "notes.set", json!({ "text": "Checked after the repair" })).unwrap();
    let blocks = json!([{ "kind": "thermal", "at": [10, 10, 100, 80], "labels": false }, { "kind": "histogram", "at": [10, 95, 90, 60], "measurement": "A" },
        { "kind": "text", "at": [10, 160, 90, 20], "text": "Seen from the street", "textScale": 1.5 }]);
    let layout = json!({ "paper": "letter", "orientation": "portrait", "dpi": 150, "textScale": 0.8, "blocks": blocks });
    run(&mut s, "report.set", json!({ "layout": layout })).unwrap();
    // An emissivity image of the image's size: 0.8 in the first row, the image's elsewhere.
    let (w, h) = (s.session().doc().unwrap().t.width(), s.session().doc().unwrap().t.height());
    let rows: Vec<String> = (0..h).map(|y| vec![if y == 0 { "0.8" } else { "0" }; w].join(";")).collect();
    std::fs::write(d.0.join("in/eps.csv"), rows.join("\n")).unwrap();
    run(&mut s, "mask.importEmissivity", json!({ "path": d.0.join("in/eps.csv") })).unwrap();
    run(&mut s, "scale.isotherm", json!({ "from": 20, "to": 30 })).unwrap();
    run(&mut s, "scale.transparent", json!({ "below": 10, "above": 40 })).unwrap();
    run(&mut s, "scale.breaks", json!({ "breaks": [15, 25] })).unwrap();
    // A comparison kept, registered by hand.
    std::fs::copy(&file, d.0.join("in/flir-after.jpg")).unwrap();
    run(&mut s, "compare.open", json!({ "path": "flir-after.jpg" })).unwrap();
    run(&mut s, "compare.registration", json!({ "dx": 1, "dy": 0, "angle": 0, "scale": 1 })).unwrap();
    run(&mut s, "compare.keep", json!({ "on": true })).unwrap();
    let report = tool_json(&mut s, "inspect", json!({}));
    assert!(report["metadata"]["radiometry"].is_object(), "the premise: a file with parameters: {}", report["metadata"]);
    assert_eq!(report["alignment_stored"], true, "the premise: a photo whose alignment is saved");
    assert_eq!(report["breaks_placed"], true, "the premise: breaks placed by hand");
    assert_eq!(report["breaks_celsius"], json!([15.0, 25.0]), "the breaks as placed");
    // The sensor log named from the read root, as the open file is: not the server's own folders.
    assert_eq!(report["sensorLog"]["path"], "log.csv");
    // Each measurement's size on the object: A (its own distance, 2 m) an area, B a spot's pixel.
    assert!(
        report["measurements"][0]["size"]["area"].is_f64() && report["measurements"][0]["size"]["distanceFrom"] == "measurement",
        "{}",
        report["measurements"][0]
    );
    assert!(report["measurements"][1]["size"]["pixel"].is_f64(), "{}", report["measurements"][1]);

    // Where inspect shows each key (a JSON pointer into its report), or why it needn't.
    // Each level of the analysis: its name, the keys it may hold, and for each key its place or why it has none.
    type Places<'a> = &'a [(&'a str, Result<&'a str, &'a str>)];
    let shown: &[(&str, &[&str], Places)] = &[
        (
            "analysis",
            keys::ANALYSIS,
            &[
                ("planck", Err("marks the file as an analysis")),
                ("version", Err("the file layout's version")),
                ("savedBy", Err("the planck that wrote the file")),
                ("file", Ok("/file")),
                ("measurements", Ok("/measurements")),
                ("parameters", Ok("/metadata/radiometry")),
                ("scale", Ok("/view")),
                ("alignment", Ok("/alignment_stored")),
                ("differences", Ok("/differences")),
                ("formulas", Ok("/formulas")),
                ("thresholds", Ok("/thresholds")),
                ("size", Ok("/size/byHand")),
                ("climate", Ok("/climate")),
                ("risk", Ok("/climate/risk")),
                ("mask", Ok("/mask")),
                ("notes", Ok("/notes")),
                ("report", Ok("/report")),
                ("emissivityImage", Ok("/emissivity_image")),
                ("compare", Ok("/kept_comparison")),
            ],
        ),
        (
            "compare",
            keys::COMPARE,
            &[
                ("file", Ok("/kept_comparison/file")),
                ("fingerprint", Err("ties the pair to the file compared's data, for the reader only")),
                ("registration", Ok("/kept_comparison/registration")),
                ("difference", Ok("/kept_comparison/difference")),
            ],
        ),
        (
            "compare registration",
            keys::COMPARE_REGISTRATION,
            &[
                ("dx", Ok("/kept_comparison/registration/dx")),
                ("dy", Ok("/kept_comparison/registration/dy")),
                ("angle", Ok("/kept_comparison/registration/angle")),
                ("scale", Ok("/kept_comparison/registration/scale")),
            ],
        ),
        (
            "file",
            keys::FILE,
            &[
                ("name", Ok("/file")),
                ("width", Ok("/width")),
                ("height", Ok("/height")),
                ("fingerprint", Err("ties the analysis to the thermogram's data, for the reader only")),
            ],
        ),
        (
            "measurement",
            keys::MEASUREMENT,
            &[
                ("name", Ok("/measurements/0/name")),
                ("shape", Ok("/measurements/0/shape")),
                ("camera", Ok("/measurements/0/camera")),
                ("parameters", Ok("/measurements/0/parameters")),
            ],
        ),
        (
            "measurement parameters",
            keys::MEASUREMENT_PARAMETERS,
            &[
                ("emissivity", Ok("/measurements/0/parameters/emissivity")),
                ("reflected", Ok("/measurements/0/parameters/reflected")),
                ("distance", Ok("/measurements/0/parameters/distance")),
            ],
        ),
        (
            "shape",
            keys::SHAPE,
            &[
                ("ellipse", Err("a shape's kind: inspect gives each measurement's shape whole, its kind included")),
                ("polygon", Err("a shape's kind: inspect gives each measurement's shape whole, its kind included")),
            ],
        ),
        (
            "parameters",
            keys::PARAMETERS,
            &[
                ("emissivity", Ok("/metadata/radiometry/emissivity")),
                ("distance", Ok("/metadata/radiometry/distance_m")),
                ("reflected", Ok("/metadata/radiometry/reflected_c")),
                ("air", Ok("/metadata/radiometry/atmosphere_c")),
                // A fraction (0–1) in inspect, in percent when saved.
                ("humidity", Ok("/metadata/radiometry/humidity")),
                ("window", Ok("/metadata/radiometry/window_transmission")),
            ],
        ),
        (
            "scale",
            keys::SCALE,
            &[
                ("palette", Ok("/view/palette")),
                ("auto", Ok("/view/auto_range")),
                ("climate", Ok("/view/climate_range")),
                ("low", Ok("/view/range/0")),
                ("high", Ok("/view/range/1")),
                ("colours", Ok("/view/colours")),
                // The temperatures; that they are placed by hand is `breaks_placed`, checked above.
                ("breaks", Ok("/breaks_celsius")),
                ("below", Ok("/view/below")),
                ("above", Ok("/view/above")),
                ("isotherm", Ok("/view/isotherm")),
            ],
        ),
        ("alignment", keys::ALIGNMENT, &[("auto", Ok("/view/auto_align")), ("shift", Ok("/view/shift"))]),
        (
            "isotherm",
            keys::ISOTHERM,
            &[("from", Ok("/view/isotherm/from")), ("to", Ok("/view/isotherm/to")), ("colour", Ok("/view/isotherm/colour"))],
        ),
        (
            "difference",
            keys::DIFFERENCE,
            &[("a", Ok("/differences/0/a")), ("ofA", Ok("/differences/0/ofA")), ("b", Ok("/differences/0/b")), ("ofB", Ok("/differences/0/ofB"))],
        ),
        (
            "formula",
            keys::FORMULA,
            // Saved by place (`m[0] - m[1]`), shown with the current names (`A - B`): the same formula.
            &[("name", Ok("/formulas/0/name")), ("formula", Ok("/formulas/0/formula"))],
        ),
        (
            "threshold",
            keys::THRESHOLD,
            &[
                ("name", Ok("/thresholds/0/name")),
                ("above", Ok("/thresholds/0/above")),
                ("below", Ok("/thresholds/1/below")),
                ("of", Ok("/thresholds/1/of")),
                ("only", Ok("/thresholds/0/only")),
                ("on", Ok("/thresholds/2/on")),
            ],
        ),
        (
            "size",
            keys::SIZE,
            &[
                ("fov", Ok("/size/byHand/fov")),
                // This file's distance is one of its parameters, so none is given by hand here; where one is (a file
                // without an atmosphere model), it is at /size/byHand/distance and /size/distance.
                ("distance", Err("given by hand only where the distance is not a parameter, as it is in this file")),
            ],
        ),
        (
            "climate",
            keys::CLIMATE,
            &[("air", Ok("/climate/air")), ("humidity", Ok("/climate/humidity")), ("outside", Ok("/climate/outside")), ("from", Ok("/climate/from"))],
        ),
        ("risk", keys::RISK, &[("humidity", Ok("/climate/risk/humidity")), ("frsi", Ok("/climate/risk/frsi")), ("show", Ok("/climate/risk/show"))]),
        ("mask region", keys::MASK, &[("name", Ok("/mask/0/name")), ("shape", Ok("/mask/0/shape")), ("parameters", Ok("/mask/0/parameters"))]),
        (
            "report",
            keys::REPORT,
            &[
                ("paper", Ok("/report/paper")),
                ("orientation", Ok("/report/orientation")),
                ("dpi", Ok("/report/dpi")),
                ("textScale", Ok("/report/textScale")),
                ("blocks", Ok("/report/blocks")),
            ],
        ),
        (
            "report block",
            keys::REPORT_BLOCK,
            &[
                ("kind", Ok("/report/blocks/0/kind")),
                ("at", Ok("/report/blocks/0/at")),
                ("labels", Ok("/report/blocks/0/labels")),
                ("measurement", Ok("/report/blocks/1/measurement")),
                ("text", Ok("/report/blocks/2/text")),
                ("textScale", Ok("/report/blocks/2/textScale")),
            ],
        ),
        (
            "emissivity image",
            keys::EMISSIVITY_IMAGE,
            &[
                ("name", Ok("/emissivity_image/name")),
                ("width", Ok("/emissivity_image/width")),
                ("height", Ok("/emissivity_image/height")),
                ("values", Err("one per pixel: inspect gives how many pixels have one and their range (pixels, min, max)")),
            ],
        ),
    ];
    // Each level the analysis has is here, and no other.
    for (level, saved) in keys::ALL {
        let row = shown.iter().find(|(l, ..)| l == level);
        let row = row.unwrap_or_else(|| panic!("an analysis's {level} isn't in this table: add it, and its keys' places in inspect"));
        assert_eq!(row.1, *saved, "{level}");
    }
    assert_eq!(shown.len(), keys::ALL.len(), "a level in this table the analysis doesn't have");
    for (level, saved, table) in shown {
        for key in *saved {
            let (_, place) = table.iter().find(|(k, _)| k == key).unwrap_or_else(|| {
                panic!("an analysis's {level} holds {key:?}, which inspect doesn't show: add it to inspect (crates/mcp/src/tools.rs) and here")
            });
            if let Ok(pointer) = place {
                // Each was set up above, so it is a value, not null.
                let at = report.pointer(pointer);
                assert!(at.is_some_and(|v| !v.is_null()), "{level} {key:?}: nothing at {pointer} in inspect: {report:#}");
            }
        }
        for (key, _) in *table {
            assert!(saved.contains(key), "{level} {key:?} is no longer saved: take it out of this table");
        }
    }
}

mod http {
    //! The Streamable HTTP transport: who may talk to the server, and the session of the one that does.

    use super::*;
    use planck_mcp::http::{Http, Request, read_head, read_request};

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";
    const HOST: &str = "127.0.0.1:8765";

    fn server(d: &Dir) -> Http {
        let access = Access::new(&d.0.join("in"), &d.0.join("out")).unwrap();
        Http::new(TOKEN.to_owned(), Some(vec![HOST.to_owned()]), Box::new(move || Ok(Server::new(access.clone())))).unwrap()
    }

    fn auth() -> String {
        format!("Bearer {TOKEN}")
    }

    /// A POST of `body` with the token, the host, JSON, and `session` when given.
    fn post(h: &mut Http, body: &Value, session: Option<&str>) -> planck_mcp::http::Response {
        let auth = auth();
        let mut headers = vec![("Host", HOST), ("Authorization", auth.as_str()), ("Content-Type", "application/json")];
        if let Some(id) = session {
            headers.push(("Mcp-Session-Id", id));
        }
        h.handle(&Request::new("POST", "/mcp", &headers, body.to_string().as_bytes()))
    }

    fn initialize(h: &mut Http) -> String {
        let r = post(h, &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }), None);
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        r.header("Mcp-Session-Id").unwrap().to_owned()
    }

    #[test]
    fn a_session_starts_with_initialize_and_every_request_names_it() {
        let d = dir("http-session");
        std::fs::create_dir_all(d.0.join("in")).unwrap();
        std::fs::create_dir_all(d.0.join("out")).unwrap();
        let mut h = server(&d);
        let list = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
        // Before initialize, and without the session's id: refused.
        assert_eq!(post(&mut h, &list, None).status, 400);
        let id = initialize(&mut h);
        let r = post(&mut h, &list, Some(&id));
        assert_eq!(r.status, 200);
        let reply: Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!(reply["id"], 2);
        assert!(reply["result"]["tools"].as_array().is_some_and(|t| !t.is_empty()));
        // A notification: accepted, no body.
        let n = post(&mut h, &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }), Some(&id));
        assert_eq!((n.status, n.body.len()), (202, 0));
        // A message the server can't take: an HTTP error too; an unknown method's error is the request's reply.
        // What a message is decides its status: a request 200, a notification or a response 202, anything else
        // 400 (with a JSON-RPC error, never reaching the session).
        for (m, want) in [
            (json!({ "jsonrpc": "2.0", "id": "s", "method": "ping" }), 200),
            (json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }), 202),
            (json!({ "jsonrpc": "2.0", "id": 5, "result": {} }), 202),
            (json!({ "jsonrpc": "2.0", "id": 5, "error": { "code": 1, "message": "x" } }), 202),
            (json!({ "jsonrpc": "2.0", "id": null, "error": { "code": 1, "message": "x" } }), 202),
            (json!([list]), 400),
            (json!(5), 400),
            (json!({}), 400),
            (json!({ "jsonrpc": "2.0" }), 400),
            (json!({ "jsonrpc": "2.0", "id": 5 }), 400),
            (json!({ "jsonrpc": "2.0", "method": 5 }), 400),
            (json!({ "jsonrpc": "2.0", "id": 1, "method": null }), 400),
            (json!({ "jsonrpc": "2.0", "id": true, "method": "ping" }), 400),
            (json!({ "jsonrpc": "2.0", "id": null, "method": "ping" }), 400),
            (json!({ "jsonrpc": "2.0", "result": 1 }), 400),
            (json!({ "jsonrpc": "2.0", "id": [1], "result": {} }), 400),
            (json!({ "jsonrpc": "2.0", "id": 1, "result": {}, "error": {} }), 400),
            (json!({ "jsonrpc": "2.0", "id": 5, "error": null }), 400),
            (json!({ "jsonrpc": "2.0", "id": 5, "error": { "code": 1.5, "message": "x" } }), 400),
            (json!({ "jsonrpc": "2.0", "id": 5, "error": { "code": 1 } }), 400),
            (json!({ "jsonrpc": "1.0", "id": 1, "method": "ping" }), 400),
            (json!({ "id": 1, "method": "ping" }), 400),
        ] {
            assert_eq!(post(&mut h, &m, Some(&id)).status, want, "{m}");
        }
        let r = post(&mut h, &json!({}), Some(&id));
        let reply: Value = serde_json::from_slice(&r.body).unwrap();
        assert!(reply["id"].is_null() && reply["error"]["code"].is_number(), "{reply}");
        assert_eq!(post(&mut h, &json!({ "jsonrpc": "2.0", "id": 3, "method": "no/such" }), Some(&id)).status, 200);
        // Another id: no such session.
        assert_eq!(post(&mut h, &list, Some("other")).status, 404);
        // initialize again: a new session, and the old one ends.
        let again = initialize(&mut h);
        assert_ne!(again, id);
        assert_eq!(post(&mut h, &list, Some(&id)).status, 404);
        assert_eq!(post(&mut h, &list, Some(&again)).status, 200);
        // An initialize that isn't a request (an invalid id, no "jsonrpc") is refused, one the server answers with
        // an error (params not an object) is that error, and one sent as a notification (in the session) is
        // accepted and passed over: none starts a session, and the one there goes on.
        for (refused, session, status) in [
            (json!({ "jsonrpc": "2.0", "id": null, "method": "initialize", "params": {} }), None, 400),
            (json!({ "id": 1, "method": "initialize", "params": {} }), None, 400),
            (json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": 5 }), None, 200),
            (json!({ "jsonrpc": "2.0", "method": "initialize", "params": {} }), Some(again.as_str()), 202),
        ] {
            let r = post(&mut h, &refused, session);
            assert_eq!(r.status, status, "{refused}");
            if status == 200 {
                let reply: Value = serde_json::from_slice(&r.body).unwrap();
                assert!(reply["error"]["code"].is_number(), "{reply}");
            }
            assert!(r.header("Mcp-Session-Id").is_none());
            assert_eq!(h.session_id(), Some(again.as_str()));
        }
        assert_eq!(post(&mut h, &list, Some(&again)).status, 200);
        // DELETE ends it: no content, and so no length.
        let auth = auth();
        let delete = |h: &mut Http, sid: &str| {
            h.handle(&Request::new("DELETE", "/mcp", &[("Host", HOST), ("Authorization", &auth), ("Mcp-Session-Id", sid)], b""))
        };
        // A protocol version not spoken: refused for a DELETE too, and the session goes on.
        let bad = h.handle(&Request::new(
            "DELETE",
            "/mcp",
            &[("Host", HOST), ("Authorization", &auth), ("Mcp-Session-Id", &again), ("MCP-Protocol-Version", "1999-01-01")],
            b"",
        ));
        assert_eq!(bad.status, 400);
        assert_eq!(h.session_id(), Some(again.as_str()));
        // An initialize naming a session that has ended: 404, and the one there goes on; naming the one there (or
        // none) starts afresh.
        let init = json!({ "jsonrpc": "2.0", "id": 7, "method": "initialize", "params": {} });
        assert_eq!(post(&mut h, &init, Some(&id)).status, 404);
        assert_eq!(h.session_id(), Some(again.as_str()));
        let r = post(&mut h, &init, Some(&again));
        assert_eq!(r.status, 200);
        let again = r.header("Mcp-Session-Id").unwrap().to_owned();
        let r = delete(&mut h, &again);
        let mut wire = Vec::new();
        r.write_to(&mut wire).unwrap();
        assert_eq!(r.status, 204);
        assert!(!String::from_utf8(wire).unwrap().to_ascii_lowercase().contains("content-length"));
        let del = |h: &mut Http, sid: &str| delete(h, sid).status;
        assert_eq!(post(&mut h, &list, Some(&again)).status, 404);
        assert_eq!(del(&mut h, &again), 404);
    }

    #[test]
    fn only_the_token_holder_on_this_machine_is_answered() {
        let d = dir("http-guard");
        std::fs::create_dir_all(d.0.join("in")).unwrap();
        std::fs::create_dir_all(d.0.join("out")).unwrap();
        let mut h = server(&d);
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }).to_string();
        let auth = auth();
        let send = |h: &mut Http, method: &str, path: &str, headers: &[(&str, &str)]| h.handle(&Request::new(method, path, headers, body.as_bytes()));
        let good = [("Host", HOST), ("Authorization", auth.as_str()), ("Content-Type", "application/json")];
        // No token, or another one (of the same length too): 401, and nothing starts.
        let r = send(&mut h, "POST", "/mcp", &good[..1]);
        assert_eq!((r.status, r.header("WWW-Authenticate")), (401, Some("Bearer")));
        let wrong = format!("Bearer {}", TOKEN.replace('0', "1"));
        assert_eq!(send(&mut h, "POST", "/mcp", &[("Host", HOST), ("Authorization", &wrong), ("Content-Type", "application/json")]).status, 401);
        assert!(h.session_id().is_none());
        // A web page (Origin), or another host name (DNS rebinding): 403, token or not.
        assert_eq!(send(&mut h, "POST", "/mcp", &[good[0], good[1], good[2], ("Origin", "http://127.0.0.1:8765")]).status, 403);
        assert_eq!(send(&mut h, "POST", "/mcp", &[("Host", "evil.example:8765"), good[1], good[2]]).status, 403);
        assert_eq!(send(&mut h, "POST", "/mcp", &good[1..]).status, 403);
        assert!(h.session_id().is_none());
        // Elsewhere than /mcp, another method, another type, a version not spoken.
        assert_eq!(send(&mut h, "POST", "/other", &good).status, 404);
        assert_eq!(send(&mut h, "GET", "/mcp", &good).status, 405);
        assert_eq!(send(&mut h, "POST", "/mcp", &[good[0], good[1], ("Content-Type", "text/plain")]).status, 415);
        assert_eq!(send(&mut h, "POST", "/mcp", &[good[0], good[1], good[2], ("MCP-Protocol-Version", "1999-01-01")]).status, 400);
        // All right: a session; the scheme in any case.
        let lower = format!("bearer {TOKEN}");
        assert_eq!(send(&mut h, "POST", "/mcp", &[good[0], ("Authorization", &lower), good[2]]).status, 200);
        assert!(h.session_id().is_some());
        // A short token, or one a header can't carry as given, can't guard the server.
        assert!(planck_mcp::http::check_token(TOKEN).is_ok());
        assert!(planck_mcp::http::check_token("short").is_err());
        assert!(planck_mcp::http::check_token(&format!("{TOKEN} x")).is_err());
        assert!(planck_mcp::http::check_token(&"é".repeat(planck_mcp::http::MIN_TOKEN)).is_err());
        // Any white space after the scheme.
        let tab = format!("Bearer\t{TOKEN}");
        assert_eq!(send(&mut h, "POST", "/mcp", &[good[0], ("Authorization", &tab), good[2]]).status, 200);
    }

    #[test]
    fn requests_are_read_within_their_limits() {
        let read = |bytes: &[u8]| read_request(&mut std::io::BufReader::new(bytes));
        let ok = read(b"POST /mcp?x=1 HTTP/1.1\r\nHost: a\r\nContent-Length: 2\r\n\r\n{}").unwrap().unwrap();
        assert_eq!((ok.method.as_str(), ok.path.as_str(), ok.header("host"), ok.body.as_slice()), ("POST", "/mcp", Some("a"), &b"{}"[..]));
        // Nothing sent: no request.
        assert!(read(b"").unwrap().is_none());
        let status = |bytes: &[u8]| read(bytes).unwrap_err().status;
        assert_eq!(status(b"POST /mcp HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n"), 411);
        assert_eq!(status(format!("POST /mcp HTTP/1.1\r\nContent-Length: {}\r\n\r\n", planck_mcp::MAX_MESSAGE + 1).as_bytes()), 413);
        assert_eq!(status(b"POST /mcp HTTP/1.1\r\nContent-Length: 5\r\n\r\n{}"), 400);
        assert_eq!(status(b"not http\r\n\r\n"), 400);
        let long = format!("POST /mcp HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(planck_mcp::http::MAX_HEAD));
        assert_eq!(status(long.as_bytes()), 431);
        let many = format!("POST /mcp HTTP/1.1\r\n{}\r\n", "X: a\r\n".repeat(101));
        assert_eq!(status(many.as_bytes()), 431);
        // A length a proxy in front might read otherwise: not digits alone, or given twice.
        assert_eq!(status(b"POST /mcp HTTP/1.1\r\nContent-Length: +2\r\n\r\n{}"), 400);
        assert_eq!(status(b"POST /mcp HTTP/1.1\r\nContent-Length: 2\r\nContent-Length: 2\r\n\r\n{}"), 400);
        // The head alone first (checked before the body is read), then the body.
        let mut r = std::io::BufReader::new(&b"POST /mcp HTTP/1.1\r\nContent-Length: 2\r\n\r\n{}"[..]);
        let mut req = planck_mcp::http::read_head(&mut r).unwrap().unwrap();
        assert!(req.body.is_empty());
        planck_mcp::http::read_body(&mut r, &mut req).unwrap();
        assert_eq!(req.body, b"{}");
        // A client too slow: 408.
        struct Slow;
        impl std::io::Read for Slow {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::TimedOut.into())
            }
        }
        assert_eq!(read_request(&mut std::io::BufReader::new(Slow)).unwrap_err().status, 408);
    }

    #[test]
    fn on_loopback_the_host_names_this_machine_or_the_address() {
        use planck_mcp::http::local_hosts;
        let hosts = local_hosts("127.0.0.2:8765".parse().unwrap()).unwrap();
        for h in ["localhost:8765", "127.0.0.1:8765", "[::1]:8765", "127.0.0.2:8765"] {
            assert!(hosts.iter().any(|a| a == h), "{h}: {hosts:?}");
        }
        assert!(!hosts.iter().any(|a| a == "localhost"), "the port is part of the name: {hosts:?}");
        assert!(local_hosts("[::1]:8765".parse().unwrap()).unwrap().iter().any(|a| a == "[::1]:8765"));
        // On port 80 clients leave the port out.
        assert!(local_hosts("127.0.0.1:80".parse().unwrap()).unwrap().iter().any(|a| a == "localhost"));
        // Elsewhere (--allow-remote) any.
        assert!(local_hosts("192.0.2.1:8765".parse().unwrap()).is_none());
    }

    #[test]
    fn an_initialize_with_bad_params_is_answered_before_a_session_is_made() {
        // A session that can't be made (--open's file gone since the start).
        let mut h = Http::new(TOKEN.to_owned(), Some(vec![HOST.to_owned()]), Box::new(|| Err("t.png is gone".to_owned()))).unwrap();
        let r = post(&mut h, &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": 5 }), None);
        let reply: Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!((r.status, reply["id"].clone()), (200, json!(1)));
        assert!(reply["error"]["code"].is_number(), "{reply}");
        // A valid one meets the failure.
        assert_eq!(post(&mut h, &json!({ "jsonrpc": "2.0", "id": 2, "method": "initialize", "params": {} }), None).status, 500);
        assert!(h.session_id().is_none());
    }

    #[test]
    fn a_reply_that_never_arrived_is_said_again() {
        let (d, _) = setup("http-undelivered");
        let access = Access::new(&d.0.join("in"), &d.0.join("out")).unwrap();
        let mut h = Http::new(TOKEN.to_owned(), Some(vec![HOST.to_owned()]), Box::new(move || Ok(Server::new(access.clone())))).unwrap();
        let id = initialize(&mut h);
        let call = |h: &mut Http, n: u64, name: &str, arguments: Value| -> String {
            let r =
                post(h, &json!({ "jsonrpc": "2.0", "id": n, "method": "tools/call", "params": { "name": name, "arguments": arguments } }), Some(&id));
            String::from_utf8(r.body).unwrap()
        };
        let named = |reply: &str| reply.contains("the open file is now t.png");
        assert!(named(&call(&mut h, 2, "run_command", json!({ "id": "file.open", "params": { "path": "t.png" } }))));
        assert!(!named(&call(&mut h, 3, "inspect", json!({}))));
        // That reply was lost on its way: the next one names the file again; another session's loss changes nothing.
        h.undelivered("another");
        assert!(!named(&call(&mut h, 4, "inspect", json!({}))));
        h.undelivered(&id);
        assert!(named(&call(&mut h, 5, "inspect", json!({}))));
    }

    #[test]
    fn only_an_http_1_1_client_asking_for_it_is_told_to_continue() {
        let head = |bytes: &[u8]| read_head(&mut std::io::BufReader::new(bytes)).unwrap().unwrap();
        assert!(head(b"POST /mcp HTTP/1.1\r\nExpect: 100-continue\r\nContent-Length: 2\r\n\r\n").expects_continue());
        assert!(!head(b"POST /mcp HTTP/1.1\r\nContent-Length: 2\r\n\r\n").expects_continue());
        assert!(!head(b"POST /mcp HTTP/1.0\r\nExpect: 100-continue\r\nContent-Length: 2\r\n\r\n").expects_continue());
    }
}

#[test]
fn stitching_reads_its_frames_from_the_read_root_and_writes_to_the_write_root() {
    let (d, mut s) = setup("stitch");
    assert!(s.call_tool("stitch_report", &args(json!({}))).unwrap_err().contains("no panorama has been stitched"));
    let scene = fixture::Scene::new(5);
    for (k, name) in ["in/a.tif", "in/b.tif", "outside.tif"].iter().enumerate() {
        let t = scene.frame(96, 72, 30.0, &fixture::ypr(18.0 * k as f64, 0.0, 0.0));
        planck_thermogram::plain::write_tiff(&t, &d.0.join(name)).unwrap();
    }
    // Stitching waits at b.tif, once armed, until the test lets it go on.
    let (armed, gate) = (std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)), Gate::default());
    let (a, g) = (armed.clone(), gate.clone());
    s.narrow_reads(move |p| {
        if a.load(std::sync::atomic::Ordering::SeqCst) && read_by(p, "planck-stitch", "b.tif") {
            g.wait();
        }
        true
    });
    // A frame outside the read root, an empty one, and a panorama outside the write root are refused.
    let outside = d.0.join("outside.tif");
    let e = run(&mut s, "stitch.run", json!({ "paths": ["a.tif", outside], "path": "p.tif", "fov": 30.0 })).unwrap_err();
    assert!(e.starts_with(&s.access().refusal(&outside, Kind::Read)), "{e}");
    assert!(run(&mut s, "stitch.run", json!({ "paths": ["a.tif", ""], "path": "p.tif", "fov": 30.0 })).is_err());
    for path in [d.0.join("in/p.tif"), PathBuf::from("../p.tif")] {
        assert!(run(&mut s, "stitch.run", json!({ "paths": ["a.tif", "b.tif"], "path": path, "fov": 30.0 })).is_err(), "{}", path.display());
    }
    assert!(!d.0.join("in/p.tif").exists() && !d.0.join("p.tif").exists());
    // Inside both, the command waits for the panorama. It is written, but opens only where the session may read.
    let e = run(&mut s, "stitch.run", json!({ "paths": ["a.tif", "b.tif"], "path": "p.tif", "fov": 30.0 })).unwrap_err();
    assert!(e.contains("Stitched 2 of 2 frames into p.tif") && e.contains("doesn't open"), "{e}");
    assert!(d.0.join("out/p.tif").is_file());
    assert!(!s.session().stitching());
    // What was made, all the same.
    let report = tool_json(&mut s, "stitch_report", json!({}));
    assert_eq!(report["frames"].as_array().unwrap().len(), 2, "{report}");
    assert!(report["pairs"][0]["accepted"].as_bool().unwrap());
    // Stitching left running between calls: its failure to open is its own news, not that of the call during
    // which it ended (which did what it was asked).
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    s.set_wait(std::time::Duration::ZERO);
    armed.store(true, std::sync::atomic::Ordering::SeqCst);
    let said = run(&mut s, "stitch.run", json!({ "paths": ["a.tif", "b.tif"], "path": "q.tif", "fov": 30.0 })).unwrap();
    assert!(said.contains("still running"), "{said}");
    gate.open();
    s.set_wait(std::time::Duration::from_secs(60));
    let said = run(&mut s, "view.unit", json!({ "unit": "k" })).unwrap();
    // Told as news of stitching started earlier (or, had it ended between the calls, as news since the last call).
    assert!(said.contains(", a failure: Stitched 2 of 2 frames into q.tif") && said.contains("doesn't open"), "{said}");
    assert!(d.0.join("out/q.tif").is_file());
    // With one folder to read and write, it opens.
    let mut same = Server::new(Access::new(&d.0.join("in"), &d.0.join("in")).unwrap());
    let said = run(&mut same, "stitch.run", json!({ "paths": ["a.tif", "b.tif"], "path": "p.tif", "fov": 30.0 })).unwrap();
    assert!(said.contains("Stitched 2 of 2 frames into p.tif"), "{said}");
    assert_eq!(same.session().doc().unwrap().path.file_name().unwrap(), "p.tif");
    // Its pixels name the frames whose temperatures they hold, as inspect lists them; another image's name none.
    let listed = tool_json(&mut same, "inspect", json!({}))["panorama_frames"].clone();
    assert_eq!(listed, json!(["a.tif", "b.tif"]));
    let t = same.session().doc().unwrap().t.clone();
    let (w, h) = (t.width(), t.height());
    let named: std::collections::HashSet<String> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .step_by(7)
        // Pixels no frame measured have no temperature to tell.
        .filter(|&(x, y)| !t.celsius()[y * w + x].is_nan())
        .filter_map(|(x, y)| tool_json(&mut same, "temperature_at", json!({ "x": x, "y": y }))["panorama_frame"].as_str().map(str::to_owned))
        .collect();
    assert_eq!(named, ["a.tif".to_owned(), "b.tif".to_owned()].into_iter().collect());
    run(&mut same, "file.open", json!({ "path": "a.tif" })).unwrap();
    assert_eq!(tool_json(&mut same, "inspect", json!({}))["panorama_frames"], Value::Null);
    assert_eq!(tool_json(&mut same, "temperature_at", json!({ "x": 0, "y": 0 }))["panorama_frame"], Value::Null);
}

/// A browse that finds no other file fails even when the panorama stitching from an earlier call opens meanwhile.
#[test]
fn a_browse_finding_nothing_fails_when_a_panorama_opens_meanwhile() {
    let (d, _) = setup("stitch-browse");
    let scene = fixture::Scene::new(5);
    for (k, name) in ["in/a.tif", "in/b.tif"].iter().enumerate() {
        let t = scene.frame(96, 72, 30.0, &fixture::ypr(18.0 * k as f64, 0.0, 0.0));
        planck_thermogram::plain::write_tiff(&t, &d.0.join(name)).unwrap();
    }
    // One folder to read and write, so the panorama opens. The stitching waits at b.tif until the search's thread
    // ends (its result sent).
    struct OpensWhenDropped(Gate);
    impl Drop for OpensWhenDropped {
        fn drop(&mut self) {
            self.0.open();
        }
    }
    thread_local! {
        static ON_EXIT: std::cell::RefCell<Option<OpensWhenDropped>> = const { std::cell::RefCell::new(None) };
    }
    let mut s = Server::new(Access::new(&d.0.join("in"), &d.0.join("in")).unwrap());
    let gate = Gate::default();
    let g = gate.clone();
    s.narrow_reads(move |p| {
        if read_by(p, "planck-stitch", "b.tif") {
            g.wait();
        }
        if std::thread::current().name() == Some("browse") {
            ON_EXIT.with(|e| {
                e.borrow_mut().get_or_insert_with(|| OpensWhenDropped(g.clone()));
            });
        }
        true
    });
    // The last in the folder (a.tif, b.tif, t.png): browsing on finds nothing.
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    s.set_wait(std::time::Duration::ZERO);
    let said = run(&mut s, "stitch.run", json!({ "paths": ["a.tif", "b.tif"], "path": "p.tif", "fov": 30.0 })).unwrap();
    assert!(said.contains("still running"), "{said}");
    s.set_wait(std::time::Duration::from_secs(60));
    let e = run(&mut s, "file.next", json!({})).unwrap_err();
    assert!(e.contains("this browse opened nothing"), "{e}");
    // Most often the panorama opened (the search's end taken in first); had both ended by one poll, it didn't, as
    // the search was still to be taken in. Either way the browse failed.
    assert!(e.contains("Stitched 2 of 2 frames into p.tif"), "{e}");
}

/// An open (read in the background) failing while stitching from an earlier call runs fails, whenever the stitching ends during the call: its
/// news, told too, never takes the open's failure's place.
#[test]
fn an_open_failing_while_stitching_runs_fails() {
    let (d, mut s) = setup("stitch-open");
    let scene = fixture::Scene::new(5);
    for (k, name) in ["in/a.tif", "in/b.tif"].iter().enumerate() {
        let t = scene.frame(96, 72, 30.0, &fixture::ypr(18.0 * k as f64, 0.0, 0.0));
        planck_thermogram::plain::write_tiff(&t, &d.0.join(name)).unwrap();
    }
    std::fs::write(d.0.join("in/broken.tif"), b"II*\0 and nothing a TIFF holds").unwrap();
    // The stitching waits at b.tif until broken.tif is being opened.
    let gate = Gate::default();
    let g = gate.clone();
    s.narrow_reads(move |p| {
        if read_by(p, "planck-stitch", "b.tif") {
            g.wait();
        }
        if read_by(p, "open", "broken.tif") {
            g.open();
        }
        true
    });
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    s.set_wait(std::time::Duration::ZERO);
    let said = run(&mut s, "stitch.run", json!({ "paths": ["a.tif", "b.tif"], "path": "q.tif", "fov": 30.0 })).unwrap();
    assert!(said.contains("still running"), "{said}");
    s.set_wait(std::time::Duration::from_secs(60));
    // Read in the background, from the folder (a.tif, b.tif, broken.tif, t.png).
    let e = run(&mut s, "file.openAt", json!({ "index": 2 })).unwrap_err();
    assert!(e.starts_with("file.openAt: broken.tif: "), "{e}");
    assert!(e.contains("from stitching started earlier") && e.contains("Stitched 2 of 2 frames into q.tif"), "{e}");
    assert!(!s.session().stitching());
}

/// A file compared with the one shown: opened within the read root alone, and seen in `inspect`.
#[test]
fn a_file_compared_is_read_within_the_root_and_inspected() {
    let d = dir("compare");
    std::fs::create_dir_all(d.0.join("in")).unwrap();
    std::fs::create_dir_all(d.0.join("out")).unwrap();
    let tif = |path: &Path, base: f32| {
        let celsius = (0..8 * 8).map(|i| base + (i % 8) as f32).collect();
        planck_thermogram::plain::write_tiff(
            &planck_thermogram::Thermogram::new(8, 8, celsius, planck_thermogram::SourceFormat::Tiff).unwrap(),
            path,
        )
        .unwrap();
    };
    tif(&d.0.join("in/a.tif"), 10.0);
    tif(&d.0.join("in/b.tif"), 30.0);
    tif(&d.0.join("out/c.tif"), 50.0);
    let mut s = Server::new(Access::new(&d.0.join("in"), &d.0.join("out")).unwrap());
    run(&mut s, "file.open", json!({ "path": d.0.join("in/a.tif") })).unwrap();
    assert_eq!(tool_json(&mut s, "inspect", json!({}))["compared"], Value::Null);
    // Outside the read root: refused, nothing compared.
    assert!(run(&mut s, "compare.open", json!({ "path": d.0.join("out/c.tif") })).is_err());
    assert!(s.session().compared().is_none());
    run(&mut s, "compare.open", json!({ "path": "b.tif" })).unwrap();
    let report = tool_json(&mut s, "inspect", json!({}));
    assert_eq!(report["compared"]["file"], "b.tif");
    assert_eq!(report["compared"]["stats"]["max"], 37.0);
    // The difference is reported while shown, or once saved; inspecting alone doesn't work it out.
    assert_eq!(report["compared"]["difference"], Value::Null);
    run(&mut s, "compare.difference", json!({ "on": true })).unwrap();
    assert_eq!(tool_json(&mut s, "inspect", json!({}))["compared"]["difference"]["median"], 20.0);
    run(&mut s, "compare.difference", json!({ "on": false })).unwrap();
    assert_eq!(tool_json(&mut s, "inspect", json!({}))["compared"]["difference"]["median"], 20.0, "kept while nothing changed");
    run(&mut s, "compare.close", json!({})).unwrap();
    assert_eq!(tool_json(&mut s, "inspect", json!({}))["compared"], Value::Null);
}

/// A pair kept that names a file outside the read root is not opened, and named only as the analysis names it.
#[test]
fn a_pair_kept_outside_the_read_root_is_neither_opened_nor_told_where_it_is() {
    let (d, mut s) = setup("kept-outside");
    std::fs::copy(d.0.join("in/t.png"), d.0.join("in/after.png")).unwrap();
    std::fs::copy(d.0.join("in/t.png"), d.0.join("outside.png")).unwrap();
    run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    run(&mut s, "compare.open", json!({ "path": "after.png" })).unwrap();
    run(&mut s, "compare.keep", json!({ "on": true })).unwrap();
    assert_eq!(tool_json(&mut s, "inspect", json!({}))["kept_comparison"]["file"], "after.png");
    // Saved by hand (the write root is elsewhere) naming the file outside, the same image.
    let side = d.0.join("in/t.png.planck.json");
    let mut v = s.session().analysis_json().unwrap();
    v["compare"]["file"] = json!("../outside.png");
    std::fs::write(&side, v.to_string()).unwrap();
    run(&mut s, "compare.close", json!({})).unwrap();
    let said = run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    assert!(said.contains("may read") && s.session().compared().is_none(), "{said}");
    let kept = &tool_json(&mut s, "inspect", json!({}))["kept_comparison"];
    assert_eq!(kept["file"], "../outside.png");
    assert_eq!(kept["open"], false);
    // A way out of the read root and back in is refused as named, as compare.open refuses it.
    assert!(run(&mut s, "compare.open", json!({ "path": "../out/../in/after.png" })).is_err());
    v["compare"]["file"] = json!("../out/../in/after.png");
    std::fs::write(&side, v.to_string()).unwrap();
    let said = run(&mut s, "file.open", json!({ "path": "t.png" })).unwrap();
    assert!(said.contains("may read") && s.session().compared().is_none(), "{said}");
    assert_eq!(tool_json(&mut s, "inspect", json!({}))["kept_comparison"]["file"], "../out/../in/after.png");
}
