//! MCP's Streamable HTTP transport (protocol 2025-06-18, "Transports"), sans I/O: [`read_request`] takes one HTTP
//! request from any reader, and [`Http::handle`] gives the response to write back. `planck-cli mcp --listen` accepts
//! the connections; the tests drive the same code with bytes.
//!
//! Only what an agent's client needs, and nothing that would open the session to others:
//! - `POST /mcp` carries one JSON-RPC message; a request gets its reply as `application/json`, a notification or a
//!   response `202 Accepted`. No server-sent events: nothing is ever sent unasked (`GET` is `405`, as the protocol
//!   allows). `DELETE /mcp` ends the session.
//! - Every request carries the token (`Authorization: Bearer …`), given when the server starts; without it, `401`.
//! - A request from a web page (with an `Origin` header) is refused, and on a loopback address the `Host` must name
//!   this machine, so a page can't reach the server through DNS rebinding.
//! - One client at a time: `initialize` starts a new planck session with a new `Mcp-Session-Id` (the previous one
//!   ends); every later request names it, or is refused (`400` without one, `404` for another).
//!
//! The body is at most [`MAX_MESSAGE`] bytes and the head [`MAX_HEAD`]; a body is sent with `Content-Length` (not
//! in chunks). Each connection carries one request (`Connection: close`); the transport reads it within a deadline.

use std::hash::BuildHasher;
use std::io::{BufRead, Read, Write};

use serde_json::Value;

use crate::{MAX_MESSAGE, PARSE_ERROR, Server, VERSIONS, error};

/// The longest request head read (the request line and the headers), bytes.
pub const MAX_HEAD: usize = 16 * 1024;

/// The most headers a request may have.
const MAX_HEADERS: usize = 100;

/// The shortest token accepted, characters (`openssl rand -hex 32` gives 64).
pub const MIN_TOKEN: usize = 32;

/// The path the server answers on.
pub const PATH: &str = "/mcp";

/// One HTTP request: its method, path (without a query), headers and body.
#[derive(Debug, Clone, Default)]
pub struct Request {
    pub method: String,
    pub path: String,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// HTTP/1.1 (not 1.0): it may ask for `100 Continue`.
    http11: bool,
}

impl Request {
    /// A request made in code (for tests and for callers that parse HTTP themselves).
    pub fn new(method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Self {
        Request {
            method: method.to_owned(),
            path: path.to_owned(),
            headers: headers.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned())).collect(),
            body: body.to_vec(),
            http11: true,
        }
    }

    /// The client waits for `100 Continue` before it sends the body (RFC 9110, 10.1.1): the transport sends one
    /// once the head is accepted, never before a refusal.
    pub fn expects_continue(&self) -> bool {
        self.http11 && self.header("Expect").is_some_and(|e| e.eq_ignore_ascii_case("100-continue"))
    }

    /// The value of header `name` (any case), the first if it is given more than once.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// The response to write back.
#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl Response {
    fn empty(status: u16) -> Self {
        Response { status, headers: Vec::new(), body: Vec::new() }
    }

    /// A short explanation as plain text (a refusal before any JSON-RPC message is read).
    fn text(status: u16, why: &str) -> Self {
        Response { status, headers: vec![("Content-Type", "text/plain; charset=utf-8".to_owned())], body: why.as_bytes().to_vec() }
    }

    fn json(status: u16, body: String) -> Self {
        Response { status, headers: vec![("Content-Type", "application/json".to_owned())], body: body.into_bytes() }
    }

    /// The refusal when every connection is taken by clients with the token.
    pub fn busy() -> Self {
        Response::text(503, "the server is busy; try again").with("Retry-After", "1".to_owned())
    }

    fn with(mut self, name: &'static str, value: String) -> Self {
        self.headers.push((name, value));
        self
    }

    /// The value of header `name` (any case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// The response as HTTP/1.1, closing the connection after it.
    pub fn write_to(&self, w: &mut impl Write) -> std::io::Result<()> {
        write!(w, "HTTP/1.1 {} {}\r\n", self.status, reason(self.status))?;
        for (name, value) in &self.headers {
            write!(w, "{name}: {value}\r\n")?;
        }
        // No length on a 204 (RFC 9110, 8.6).
        if self.status != 204 {
            write!(w, "Content-Length: {}\r\n", self.body.len())?;
        }
        write!(w, "Connection: close\r\n\r\n")?;
        w.write_all(&self.body)?;
        w.flush()
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        411 => "Length Required",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "",
    }
}

/// Reads one request from `r`: `None` when the connection closed before one began, or the response refusing it
/// (too large, not HTTP, no length, too slow).
pub fn read_request(r: &mut impl BufRead) -> Result<Option<Request>, Response> {
    let Some(mut req) = read_head(r)? else { return Ok(None) };
    read_body(r, &mut req)?;
    Ok(Some(req))
}

/// The refusal for a read that failed: `408` when the client took too long.
fn unread(e: &std::io::Error, what: &str) -> Response {
    match e.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => Response::text(408, "the request took too long to send"),
        _ => Response::text(400, &format!("{what} could not be read")),
    }
}

/// Reads a request's head (the request line and the headers) from `r`, its body left to [`read_body`]: `None`
/// when the connection closed before one began, or the response refusing it. A body the head announces is
/// checked here (its length given once, as digits, at most [`MAX_MESSAGE`]), so it is refused before it is read.
pub fn read_head(r: &mut impl BufRead) -> Result<Option<Request>, Response> {
    let bad = |why: &str| Response::text(400, why);
    let mut head = 0usize;
    let mut line = Vec::new();
    // The head, line by line, at most MAX_HEAD bytes in all.
    let mut next_line = |r: &mut dyn BufRead, line: &mut Vec<u8>| -> Result<usize, Response> {
        line.clear();
        let left = MAX_HEAD.saturating_sub(head);
        let n = r.take(u64::try_from(left).unwrap_or(u64::MAX).saturating_add(1)).read_until(b'\n', line).map_err(|e| unread(&e, "the request"))?;
        head = head.saturating_add(n);
        if head > MAX_HEAD {
            return Err(Response::text(431, "the request's head is too large"));
        }
        if n > 0 && !line.ends_with(b"\n") {
            return Err(bad("the request ended early"));
        }
        Ok(n)
    };
    if next_line(r, &mut line)? == 0 {
        return Ok(None);
    }
    let text = |line: &[u8]| -> Result<String, Response> {
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        String::from_utf8(line.to_vec()).map_err(|_| bad("the request's head is not text"))
    };
    let request_line = text(&line)?;
    let mut parts = request_line.split(' ');
    let (Some(method), Some(target), Some(version), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return Err(bad("not an HTTP request"));
    };
    if !version.starts_with("HTTP/1.") || method.is_empty() || !target.starts_with('/') {
        return Err(bad("not an HTTP/1 request"));
    }
    let path = target.split('?').next().unwrap_or_default().to_owned();
    let mut headers = Vec::new();
    loop {
        if next_line(r, &mut line)? == 0 {
            return Err(bad("the request ended early"));
        }
        let header = text(&line)?;
        if header.is_empty() {
            break;
        }
        let (name, value) = header.split_once(':').ok_or_else(|| bad("a header without a colon"))?;
        if name.is_empty() || name.contains(|c: char| c.is_whitespace()) {
            return Err(bad("a header with a bad name"));
        }
        if headers.len() >= MAX_HEADERS {
            return Err(Response::text(431, "too many headers"));
        }
        headers.push((name.to_owned(), value.trim().to_owned()));
    }
    let req = Request { method: method.to_owned(), path, headers, body: Vec::new(), http11: version == "HTTP/1.1" };
    if req.header("Transfer-Encoding").is_some() {
        return Err(Response::text(411, "send the body with Content-Length, not in chunks"));
    }
    body_length(&req)?;
    Ok(Some(req))
}

/// The body's length as the head gives it: once, in digits alone (a proxy in front reads it as planck does).
fn body_length(req: &Request) -> Result<usize, Response> {
    let mut given = req.headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("Content-Length"));
    let length = match (given.next(), given.next()) {
        (None, _) => 0,
        (Some(_), Some(_)) => return Err(Response::text(400, "Content-Length is given more than once")),
        (Some((_, n)), None) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => n.parse::<usize>().unwrap_or(usize::MAX),
        (Some(_), None) => return Err(Response::text(400, "Content-Length is not a number")),
    };
    if length > MAX_MESSAGE {
        return Err(Response::text(413, &format!("a message is at most {MAX_MESSAGE} bytes")));
    }
    Ok(length)
}

/// Reads the body [`read_head`]'s request announces.
pub fn read_body(r: &mut impl BufRead, req: &mut Request) -> Result<(), Response> {
    let length = body_length(req)?;
    let mut body = Vec::with_capacity(length);
    r.take(u64::try_from(length).unwrap_or(u64::MAX)).read_to_end(&mut body).map_err(|e| unread(&e, "the body"))?;
    if body.len() != length {
        return Err(Response::text(400, "the body is shorter than its Content-Length"));
    }
    req.body = body;
    Ok(())
}

/// The `Host` values a server listening on `bound` accepts: on a loopback address this machine's names and the
/// address itself, with the port (without it on port 80, where clients leave it out); `None` (any) elsewhere.
pub fn local_hosts(bound: std::net::SocketAddr) -> Option<Vec<String>> {
    if !bound.ip().is_loopback() {
        return None;
    }
    let mut names = vec!["localhost".to_owned(), "127.0.0.1".to_owned(), "[::1]".to_owned()];
    let own = match bound {
        std::net::SocketAddr::V4(a) => a.ip().to_string(),
        std::net::SocketAddr::V6(a) => format!("[{}]", a.ip()),
    };
    if !names.contains(&own) {
        names.push(own);
    }
    let port = bound.port();
    let mut hosts: Vec<String> = names.iter().map(|n| format!("{n}:{port}")).collect();
    if port == 80 {
        hosts.extend(names);
    }
    Some(hosts)
}

/// Who may talk to the server: checked on a request's head alone, so a connection without the token can be
/// told apart (and closed) before its body is read.
#[derive(Clone)]
pub struct Gate {
    token: String,
    /// The `Host` values accepted ([`local_hosts`]); `None`: any.
    hosts: Option<Vec<String>>,
}

impl Gate {
    /// Refused when the token isn't one [`check_token`] accepts.
    pub fn new(token: String, hosts: Option<Vec<String>>) -> Result<Self, String> {
        check_token(&token)?;
        Ok(Gate { token, hosts })
    }

    /// `Ok` when `req` (its head is enough) is for this server, from this machine's clients and not a web page,
    /// with the token; otherwise the refusal.
    pub fn admit(&self, req: &Request) -> Result<(), Response> {
        if req.path != PATH {
            return Err(Response::text(404, &format!("the server answers on {PATH}")));
        }
        if let Some(hosts) = &self.hosts
            && !req.header("Host").is_some_and(|h| hosts.iter().any(|a| a.eq_ignore_ascii_case(h)))
        {
            return Err(Response::text(403, "Host is not this machine"));
        }
        // A web page's request: refused, whatever it carries (agents' clients send no Origin).
        if req.header("Origin").is_some() {
            return Err(Response::text(403, "requests from web pages are refused"));
        }
        if !self.authorised(req) {
            return Err(Response::text(401, "a token is required: Authorization: Bearer <token>").with("WWW-Authenticate", "Bearer".to_owned()));
        }
        Ok(())
    }

    /// The token, compared in time that doesn't depend on where it differs.
    fn authorised(&self, req: &Request) -> bool {
        // The scheme in any case, then any white space (RFC 9110, 11.1 and 11.4).
        let Some((scheme, given)) = req.header("Authorization").and_then(|a| a.split_once([' ', '\t'])) else { return false };
        if !scheme.eq_ignore_ascii_case("Bearer") {
            return false;
        }
        let (a, b) = (given.trim().as_bytes(), self.token.as_bytes());
        a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
    }
}

/// Why `token` can't guard the server: shorter than [`MIN_TOKEN`] characters, or holding anything but visible ASCII
/// (what a header carries as given).
pub fn check_token(token: &str) -> Result<(), String> {
    if !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("the token holds a character that isn't visible ASCII (a space, a control character, an accent)".to_owned());
    }
    if token.len() < MIN_TOKEN {
        return Err(format!("the token is {} characters; it must be at least {MIN_TOKEN} (openssl rand -hex 32 makes one)", token.len()));
    }
    Ok(())
}

/// Makes the planck session a new client works with (the folders, a file opened at start).
pub type NewServer = Box<dyn FnMut() -> Result<Server, String> + Send>;

/// The HTTP side of the server: who may talk to it, and the session of the client that does.
pub struct Http {
    gate: Gate,
    new_server: NewServer,
    session: Option<(String, Server)>,
    started: u64,
}

impl Http {
    /// Refused when the token isn't one [`check_token`] accepts.
    pub fn new(token: String, hosts: Option<Vec<String>>, new_server: NewServer) -> Result<Self, String> {
        Ok(Http { gate: Gate::new(token, hosts)?, new_server, session: None, started: 0 })
    }

    /// Who may talk to the server, for the transport to check a request's head before it reads the body.
    pub fn gate(&self) -> Gate {
        self.gate.clone()
    }

    /// The reply to a request in session `session` never reached the client: the open file it named isn't known
    /// to the agent, so the next reply names it again.
    pub fn undelivered(&mut self, session: &str) {
        if let Some((id, server)) = &mut self.session
            && id == session
        {
            server.forget_told();
        }
    }

    /// The session's id, while a client has one.
    pub fn session_id(&self) -> Option<&str> {
        self.session.as_ref().map(|(id, _)| id.as_str())
    }

    /// The response to `req`.
    pub fn handle(&mut self, req: &Request) -> Response {
        if let Err(refused) = self.gate.admit(req) {
            return refused;
        }
        // For every method, before anything changes (a DELETE too).
        if let Some(v) = req.header("MCP-Protocol-Version")
            && !VERSIONS.contains(&v)
        {
            return Response::text(400, &format!("protocol version {v} is not one this server speaks ({})", VERSIONS.join(", ")));
        }
        match req.method.as_str() {
            "POST" => self.post(req),
            "DELETE" => match (req.header("Mcp-Session-Id"), self.session_id()) {
                (Some(asked), Some(current)) if asked == current => {
                    self.session = None;
                    Response::empty(204)
                }
                (None, _) => Response::text(400, "Mcp-Session-Id is required"),
                _ => Response::text(404, "no such session"),
            },
            _ => Response::text(405, "POST a message, or DELETE the session").with("Allow", "POST, DELETE".to_owned()),
        }
    }

    fn post(&mut self, req: &Request) -> Response {
        if !req.header("Content-Type").is_some_and(|t| t.split(';').next().is_some_and(|t| t.trim().eq_ignore_ascii_case("application/json"))) {
            return Response::text(415, "a message is sent as application/json");
        }
        let Ok(text) = std::str::from_utf8(&req.body) else {
            return Response::json(400, crate::not_utf8());
        };
        let msg = match serde_json::from_str::<Value>(text) {
            Ok(msg) => msg,
            Err(e) => return Response::json(400, error(Value::Null, PARSE_ERROR, &format!("not JSON: {e}")).to_string()),
        };
        // What the message is, from its shape alone; one that is none of the three never reaches the session.
        let kind = match kind(&msg) {
            Ok(kind) => kind,
            Err(why) => return Response::json(400, error(Value::Null, crate::INVALID_REQUEST, why).to_string()),
        };
        let initialize = kind == Kind::Request && msg.get("method").and_then(Value::as_str) == Some("initialize");
        if initialize {
            // Naming a session that has ended: 404, as for any request (one without an id starts afresh).
            if let Some(asked) = req.header("Mcp-Session-Id")
                && self.session_id() != Some(asked)
            {
                return Response::text(404, "no such session (initialize again, without it)");
            }
            // Its params, before a session is made (which opens --open's file, and could fail for its own reasons).
            if msg.get("params").is_some_and(|p| !(p.is_null() || p.is_object())) {
                return Response::json(
                    200,
                    error(msg.get("id").cloned().unwrap_or_default(), crate::INVALID_PARAMS, "params is an object").to_string(),
                );
            }
            // A new client, or the same one starting again: a new planck session, and the old one ends.
            let server = match (self.new_server)() {
                Ok(server) => server,
                Err(e) => return Response::text(500, &e),
            };
            let mut server = server;
            let Some(reply) = server.handle(&msg) else { return Response::text(500, "the server gave no reply") };
            // Refused (no result): the session there was goes on.
            if reply.get("result").is_none() {
                return Response::json(200, reply.to_string());
            }
            self.started = self.started.wrapping_add(1);
            let id = session_id(self.started);
            self.session = Some((id.clone(), server));
            return Response::json(200, reply.to_string()).with("Mcp-Session-Id", id);
        }
        let Some(asked) = req.header("Mcp-Session-Id") else {
            return Response::text(400, "Mcp-Session-Id is required (initialize first)");
        };
        match &mut self.session {
            Some((current, server)) if current == asked => match (kind, server.handle(&msg)) {
                (Kind::Request, Some(reply)) => Response::json(200, reply.to_string()),
                // A request the server didn't answer (none such today): said, not passed over as accepted.
                (Kind::Request, None) => Response::text(500, "the server gave no reply"),
                // A notification or a response: accepted, whatever it says.
                (Kind::Notification | Kind::Response, _) => Response::empty(202),
            },
            _ => Response::text(404, "no such session (initialize again)"),
        }
    }
}

/// What a JSON-RPC message is (JSON-RPC 2.0, 4 and 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A method and an id (a string or a number): answered.
    Request,
    /// A method and no id.
    Notification,
    /// A result or an error, no method: the client's answer to the server (it sends no requests).
    Response,
}

/// The message's [`Kind`], or why it is none: the transport answers those with `400`, as Streamable HTTP asks for
/// what the server can't accept.
fn kind(msg: &Value) -> Result<Kind, &'static str> {
    let Some(obj) = msg.as_object() else { return Err("a message is one JSON object") };
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err("a message has \"jsonrpc\": \"2.0\"");
    }
    let id = obj.get("id");
    let id_ok = |null: bool| id.is_none_or(|id| id.is_string() || id.is_number() || (null && id.is_null()));
    match (obj.get("method"), obj.contains_key("result"), obj.contains_key("error")) {
        (Some(Value::String(_)), false, false) if id.is_none() => Ok(Kind::Notification),
        (Some(Value::String(_)), false, false) if id_ok(false) => Ok(Kind::Request),
        (Some(Value::String(_)), false, false) => Err("id must be a string or a number"),
        (Some(_), ..) => Err("method must be a string, alone"),
        // A response names the request it answers (an error may say null: the request couldn't be read).
        (None, true, false) if id.is_some() && id_ok(false) => Ok(Kind::Response),
        (None, false, true) if id.is_some() && id_ok(true) && error_ok(obj.get("error")) => Ok(Kind::Response),
        (None, false, true) if id.is_some() && id_ok(true) => Err("an error has an integer code and a message"),
        (None, true, false) | (None, false, true) => Err("a response has the id of the request it answers"),
        (None, true, true) => Err("a response has a result or an error, not both"),
        (None, false, false) => Err("a message has a method, a result or an error"),
    }
}

/// A JSON-RPC error object: an integer `code` and a string `message` (JSON-RPC 2.0, 5.1).
fn error_ok(e: Option<&Value>) -> bool {
    e.and_then(Value::as_object)
        .is_some_and(|e| e.get("code").is_some_and(|c| c.is_i64() || c.is_u64()) && e.get("message").is_some_and(Value::is_string))
}

/// A session id no one can guess: hashed with the secret keys the standard library draws from the system for its
/// hash maps (128 bits, drawn once per thread and stepped for each map), as visible ASCII. The token guards the
/// server; the id only tells one client's session from the next.
fn session_id(n: u64) -> String {
    let keys = std::collections::hash_map::RandomState::new();
    format!("{:016x}{:016x}", keys.hash_one(n), keys.hash_one(!n))
}
