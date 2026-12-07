//! The MCP server: the protocol, the tools, and the folders an agent may read and write.

use std::path::{Path, PathBuf};

use planck_mcp::access::{self, Kind};
use planck_mcp::{Access, Server};
use serde_json::{Map, Value, json};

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
        if c.keys.contains(&"path") {
            assert!(access::files(c.id).is_some(), "{} takes a path the MCP server doesn't check (crates/mcp/src/access.rs)", c.id);
        }
    }
}

#[test]
fn files_outside_the_read_root_are_refused() {
    let (d, mut s) = setup("read");
    thermogram(&d.0.join("outside.png"));
    for path in [d.0.join("outside.png"), PathBuf::from("../outside.png"), d.0.join("out/../outside.png")] {
        let e = run(&mut s, "file.open", json!({ "path": path })).unwrap_err();
        assert!(e.contains("outside"), "{}: {e}", path.display());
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
    assert!(run(&mut s, "analysis.save", json!({})).is_err());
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
        matches!(s.session().sidecar_state(), planck_engine::analysis::SidecarState::Refused(why) if why.contains("outside")),
        "{:?}",
        s.session().sidecar_state()
    );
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
    assert!(e.contains("folder"), "{e}");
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
    assert!(e.contains("link"), "{e}");
    // A trailing `/` or `/.` names a folder: refused as such, before any link is looked at.
    for path in ["alias.csv/", "alias.csv/.", "new.csv/."] {
        let e = run(&mut s, "export.temperatures", json!({ "path": path })).unwrap_err();
        assert!(e.contains("folder"), "{path}: {e}");
    }
    assert!(!d.0.join("new.csv").exists());
    let e = run(&mut s, "analysis.save", json!({ "replace": true })).unwrap_err();
    assert!(e.contains("link"), "{e}");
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
