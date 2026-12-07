//! W3C WebDriver classic HTTP endpoint (the subset wptrunner needs to open a session).
//!
//! Spec: <https://w3c.github.io/webdriver/>. The same loopback socket serves the BiDi
//! WebSocket upgrade (`Upgrade: websocket` on `/session`) and these classic HTTP
//! commands, so one port covers both protocols and `GET /status` is shared.
//!
//! Implemented commands (W3C WebDriver §6.3):
//!
//! - `GET /status`
//! - `POST /session`, `DELETE /session/{session id}`
//! - `POST /session/{session id}/url`, `GET /session/{session id}/url`
//! - `GET /session/{session id}/title`
//! - `POST /session/{session id}/execute/sync`
//! - `GET /session/{session id}/window`, `POST /session/{session id}/window`,
//!   `GET /session/{session id}/window/handles`
//! - `GET /session/{session id}/window/rect`, `POST /session/{session id}/window/rect`
//! - `GET /session/{session id}/timeouts`, `POST /session/{session id}/timeouts`
//! - `GET /session/{session id}/screenshot`
//!
//! Everything else (element commands, actions, `execute/async`, alerts, cookies,
//! frames, `window/new`) answers the spec `unknown command` JSON with HTTP 404;
//! a known path with the wrong method answers `unknown method` with HTTP 405.
//!
//! Known limitations, by name: one classic session at a time; scripts run in a realm
//! rebuilt per call ([`megi_webview::render::evaluate_on_document`]), so page globals
//! do not survive between commands (wptrunner's testharness polling needs a persistent
//! realm next); window position is always `(0, 0)` and resizes only affect later
//! renders; element handles are not implemented, so returned values are plain JSON.

mod commands;

use std::io::{self, Read};
use std::net::TcpStream;
use std::time::Duration;

use serde_json::{Value, json};

use super::{BiDiSession, SharedBiDi};
use crate::devtools::ws;

/// Bound request-head limit (same rule as the BiDi/DevTools transport).
const MAX_HEAD_BYTES: usize = 16 * 1024;
/// Bound JSON body accepted by the classic endpoint.
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
/// Socket read/write timeout for one request.
const SOCKET_TIMEOUT: Duration = Duration::from_secs(10);

/// Timeout configuration reported by `GET /timeouts` (W3C WebDriver §8.6).
#[derive(Clone, Debug)]
struct Timeouts {
    script: u64,
    page_load: u64,
    implicit: u64,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            script: 30_000,
            page_load: 300_000,
            implicit: 0,
        }
    }
}

/// Classic-session bookkeeping stored next to the shared BiDi state.
pub(crate) struct ClassicSession {
    next_id: u64,
    session_id: Option<String>,
    context_id: Option<String>,
    timeouts: Timeouts,
}

impl ClassicSession {
    pub(crate) fn new() -> Self {
        Self {
            next_id: 0,
            session_id: None,
            context_id: None,
            timeouts: Timeouts::default(),
        }
    }

    fn allocate_id(&mut self) -> String {
        self.next_id += 1;
        format!("megi-classic-{}", self.next_id)
    }

    fn timeouts_json(&self) -> Value {
        json!({
            "script": self.timeouts.script,
            "pageLoad": self.timeouts.page_load,
            "implicit": self.timeouts.implicit,
        })
    }
}

/// Reads one HTTP request (head plus `Content-Length` body) from `stream`.
///
/// The BiDi/DevTools transport only needs the head; WebDriver classic commands
/// (`POST /session`, `execute/sync`, ...) carry JSON bodies, so this reader keeps
/// the bytes that arrive after the blank line instead of dropping them.
pub(crate) fn read_http_request(stream: &mut TcpStream) -> io::Result<(String, Vec<u8>)> {
    let _ = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
    let _ = stream.set_write_timeout(Some(SOCKET_TIMEOUT));
    let mut buffer = Vec::with_capacity(1024);
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break position + 4;
        }
        if buffer.len() >= MAX_HEAD_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "request head too large",
            ));
        }
        let count = stream.read(&mut chunk)?;
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "incomplete request",
            ));
        }
        buffer.extend_from_slice(&chunk[..count]);
    };
    let head = String::from_utf8_lossy(&buffer[..head_end]).into_owned();
    let expected = ws::header(&head, "content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if expected > MAX_BODY_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "request body too large",
        ));
    }
    let mut body = buffer[head_end..].to_vec();
    while body.len() < expected {
        let count = stream.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..count]);
    }
    body.truncate(expected);
    Ok((head, body))
}

/// Dispatches one classic HTTP command and returns `(HTTP status, JSON body)`.
pub(crate) fn handle(state: &SharedBiDi, method: &str, path: &str, body: &[u8]) -> (u16, Value) {
    let segments: Vec<&str> = path
        .trim_matches('/')
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    if segments == ["status"] {
        return match method {
            "GET" => success(json!({
                "ready": true,
                "message": "Megi WebDriver ready",
            })),
            _ => unknown_method(),
        };
    }
    let mut session = state.lock().unwrap_or_else(|poison| poison.into_inner());
    dispatch(&mut session, method, &segments, body)
}

fn dispatch(
    session: &mut BiDiSession,
    method: &str,
    segments: &[&str],
    body: &[u8],
) -> (u16, Value) {
    match segments {
        ["session"] => match method {
            "POST" => commands::new_session(session, body),
            _ => unknown_method(),
        },
        ["session", id, rest @ ..] => {
            if session.classic.session_id.as_deref() != Some(*id) {
                return invalid_session(id);
            }
            commands::route_session(session, method, rest, body)
        }
        _ => unknown_command(method, segments),
    }
}

fn success(value: Value) -> (u16, Value) {
    (200, json!({ "value": value }))
}

// W3C WebDriver §6.3: errors carry `error`, `message` and `stacktrace` under `value`.
fn error(status: u16, code: &str, message: &str) -> (u16, Value) {
    (
        status,
        json!({
            "value": {
                "error": code,
                "message": message,
                "stacktrace": "",
            }
        }),
    )
}

fn invalid_argument(message: &str) -> (u16, Value) {
    error(400, "invalid argument", message)
}

fn invalid_session(id: &str) -> (u16, Value) {
    error(
        404,
        "invalid session id",
        &format!("unknown session id {id}"),
    )
}

fn unknown_command(method: &str, segments: &[&str]) -> (u16, Value) {
    error(
        404,
        "unknown command",
        &format!("unknown command {method} /{}", segments.join("/")),
    )
}

fn unknown_method() -> (u16, Value) {
    error(405, "unknown method", "method not allowed for this command")
}
