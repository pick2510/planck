//! planck's MCP server (L2): an agent (Claude Code, Claude Desktop, Cursor, VS Code…) drives one [`Session`]
//! through the engine's commands, reads temperatures and measurements, and looks at the picture.
//!
//! Sans I/O: [`Server::handle_line`] takes one JSON-RPC message (one line of the stdio transport) and gives back
//! the reply, and [`http`] does the same for one HTTP request (`planck-cli mcp --listen`), so `planck-cli mcp` and
//! the tests drive the same code. The design follows RustGIS's MCP server
//! (Apache-2.0) and the Craft apps' `<app>-cli mcp` (`--automation-read-root`, `--automation-write-root`); no
//! code was taken from either.
//!
//! The client asks its user before a tool call; the server adds its own floor ([`access`]): files are read only
//! from the read root and written only to the write root, and a command that takes a path it doesn't know how to
//! check is refused.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable, clippy::indexing_slicing)]

pub mod access;
mod base64;
pub mod http;
mod tools;

use planck_engine::Session;
use serde_json::{Map, Value, json};

pub use access::Access;

/// The protocol versions this server speaks, newest first; a client asking for another gets the newest.
pub const VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// The longest message read (bytes); the transport drops longer lines and replies with a parse error.
pub const MAX_MESSAGE: usize = 1 << 20;

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const INTERNAL_ERROR: i64 = -32603;

/// What the model is told about the server when it connects.
const INSTRUCTIONS: &str = "planck is a viewer for thermograms (thermal images). This server holds one planck session and acts on it.\n\
- Open a thermogram with run_command file.open {\"path\": …}. Paths are read from the read root and written to the write root given when the server started; a relative path is taken from that root.\n\
- Every action of the viewer is a command: list_commands finds one (with its parameters and whether it can run now), run_command runs it. Pass only the parameter keys a command lists.\n\
- inspect gives the open file's format, size, temperature statistics, camera information, every measurement's reading, the differences between them and the formulas' values; temperature_at reads one pixel; profile gives the temperatures along a line or polyline; histogram how a measurement's (or the image's) temperatures are spread.\n\
- view shows the picture as the viewer would (view mode, palette, range, measurements are not drawn): look after changing it. report shows the report page (the measurements drawn and named, the colour bar, tables, plots, parameters, provenance and notes); notes.set, report.set and report.paper change it, export.report saves it.\n\
- Temperatures are in °C, except differences (kelvin) and formula values (temperatures in inspect's formula_unit, the unit shown, which view.unit changes; .length and .area in m and m²); pixel coordinates are thermal pixels from the top left.\n\
- planck never writes a thermogram. analysis.save keeps measurements, differences, formulas and parameters in <file>.planck.json beside it; exports write new files.";

/// One MCP session: the planck session it drives and the folders it may use.
pub struct Server {
    session: Session,
    access: Access,
    /// The open file as the last reply left it (see `tools::call`).
    told: Option<(std::path::PathBuf, u64)>,
    /// News from background work taken in for the reply being built (passed on even if the tool panics).
    pending: Vec<String>,
    /// How long a call waits for background work (`tools::SETTLE`; shorter in tests).
    wait: std::time::Duration,
}

impl Server {
    pub fn new(access: Access) -> Self {
        let mut session = Session::default();
        session.set_read_sidecars(true);
        // What the session reads by itself (the folder's other thermograms, thumbnails, the analysis beside a file)
        // is held to the read root too, links resolved.
        let guard = access.clone();
        session.set_read_guard(Some(std::sync::Arc::new(move |p: &std::path::Path| guard.check(p, access::Kind::Read).is_ok())));
        Server { session, access, told: None, pending: Vec::new(), wait: tools::SETTLE }
    }

    /// How long a call waits for background work before replying that it still runs (10 s unless set).
    pub fn set_wait(&mut self, wait: std::time::Duration) {
        self.wait = wait;
    }

    /// The next reply names the open file even if it hasn't changed: for a file opened by a call the agent never
    /// saw (`planck-cli mcp --open`).
    pub fn forget_told(&mut self) {
        self.told = None;
    }

    /// Narrows what the session reads by itself to what `also` admits too (within the read root still): for tests,
    /// a check that holds background work at a file until the test lets it go on.
    #[doc(hidden)]
    pub fn narrow_reads(&mut self, also: impl Fn(&std::path::Path) -> bool + Send + Sync + 'static) {
        let guard = self.access.clone();
        self.session.set_read_guard(Some(std::sync::Arc::new(move |p: &std::path::Path| guard.check(p, access::Kind::Read).is_ok() && also(p))));
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn access(&self) -> &Access {
        &self.access
    }

    /// Tool `name` with `args`, as `tools/call` runs it: its result's content, or the tool error.
    pub fn call_tool(&mut self, name: &str, args: &Map<String, Value>) -> Result<Vec<Value>, String> {
        tools::call(self, name, args)
    }

    /// One line of the stdio transport: the reply to write back, if the message wants one.
    pub fn handle_line(&mut self, line: &str) -> Option<String> {
        let reply = match serde_json::from_str::<Value>(line) {
            Ok(msg) => self.handle(&msg)?,
            Err(e) => error(Value::Null, PARSE_ERROR, &format!("not JSON: {e}")),
        };
        Some(reply.to_string())
    }

    /// One JSON-RPC message: the reply for a request, `None` for a notification or a response.
    pub fn handle(&mut self, msg: &Value) -> Option<Value> {
        let Some(obj) = msg.as_object() else {
            // A batch, or anything else: not part of the protocol versions spoken here.
            return Some(error(Value::Null, INVALID_REQUEST, "a message is one JSON object"));
        };
        // A response (to a request of ours; none are sent) gets no reply, as JSON-RPC asks.
        if obj.get("method").is_none() && (obj.contains_key("result") || obj.contains_key("error")) {
            return None;
        }
        // MCP's ids are strings or numbers; any other (null included) is answered as invalid rather than run.
        if obj.get("id").is_some_and(|id| !(id.is_string() || id.is_number())) {
            return Some(error(Value::Null, INVALID_REQUEST, "id must be a string or a number"));
        }
        let id = obj.get("id").cloned();
        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            return id.map(|id| error(id, INVALID_REQUEST, "method is required"));
        };
        // Notifications (no id) get no reply, whatever they say.
        let id = id?;
        let empty = Map::new();
        let params = match obj.get("params") {
            None | Some(Value::Null) => &empty,
            Some(Value::Object(m)) => m,
            Some(_) => return Some(error(id, INVALID_PARAMS, "params is an object")),
        };
        Some(match method {
            "initialize" => result(id, initialize(params)),
            "ping" => result(id, json!({})),
            "tools/list" => result(id, json!({ "tools": tools::list() })),
            "tools/call" => {
                let Some(name) = params.get("name").and_then(Value::as_str) else {
                    return Some(error(id, INVALID_PARAMS, "name is required"));
                };
                let args = match params.get("arguments") {
                    None | Some(Value::Null) => Map::new(),
                    Some(Value::Object(m)) => m.clone(),
                    Some(_) => return Some(error(id, INVALID_PARAMS, "arguments is an object")),
                };
                if !tools::exists(name) {
                    return Some(error(id, INVALID_PARAMS, &format!("unknown tool {name:?}")));
                }
                // The last resort of rule 1: a bug in a tool ends that call, not the agent's session.
                let call = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| tools::call(self, name, &args)));
                match call {
                    Ok(Ok(content)) => result(id, json!({ "content": content, "isError": false })),
                    Ok(Err(e)) => result(id, json!({ "content": [text(&e)], "isError": true })),
                    Err(_) => {
                        // What background work said, and the open file if it changed, still reach the agent.
                        let news = tools::closing_notes(self, "planck said");
                        let mut message = format!("{name} failed unexpectedly; the session may be in an odd state");
                        for n in news {
                            message = format!("{message}\n{n}");
                        }
                        error(id, INTERNAL_ERROR, &message)
                    }
                }
            }
            "resources/list" => result(id, json!({ "resources": [] })),
            "prompts/list" => result(id, json!({ "prompts": [] })),
            _ => error(id, METHOD_NOT_FOUND, &format!("unknown method {method:?}")),
        })
    }
}

/// The reply to a line longer than [`MAX_MESSAGE`], which the transport doesn't read.
pub fn too_long() -> String {
    error(Value::Null, PARSE_ERROR, &format!("a message is at most {MAX_MESSAGE} bytes")).to_string()
}

/// The reply to a line that isn't UTF-8.
pub fn not_utf8() -> String {
    error(Value::Null, PARSE_ERROR, "a message is UTF-8").to_string()
}

fn initialize(params: &Map<String, Value>) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let version = asked.filter(|v| VERSIONS.contains(v)).or(VERSIONS.first().copied()).unwrap_or_default();
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "planck", "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    })
}

fn result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// A text item of a tool's result.
fn text(s: &str) -> Value {
    json!({ "type": "text", "text": s })
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_gives_the_rfc_4648_test_vectors() {
        let cases = [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")];
        for (plain, coded) in cases {
            assert_eq!(super::base64::encode(plain.as_bytes()), coded);
        }
    }
}
