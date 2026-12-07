#![forbid(unsafe_code)]
#![cfg(feature = "full")]
//! Classic W3C WebDriver HTTP E2E tests over the real loopback endpoint.
//!
//! The same socket serves BiDi WebSocket upgrades and classic HTTP commands;
//! these tests drive the classic subset wptrunner needs to open a session:
//! `/status`, `POST /session`, navigation, script execution, title, window rect
//! and `DELETE /session/{id}` (W3C WebDriver §6.3 command table).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use megi_browser::webdriver::spawn;
use megi_webview::render::RenderOptions;
use serde_json::{Value, json};

/// Sends one HTTP/1.1 request with an optional JSON body and parses the
/// `(status code, JSON body)` pair (the endpoint always answers `{"value": ...}`).
fn exchange(addr: SocketAddr, method: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
    let payload = body.map(ToString::to_string).unwrap_or_default();
    let request = format!(
        "{method} {path} HTTP/1.1\r\n\
         Host: {addr}\r\n\
         Accept: application/json\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n{payload}",
        payload.len()
    );
    let mut stream = TcpStream::connect(addr).expect("connect webdriver");
    stream
        .set_read_timeout(Some(Duration::from_secs(120)))
        .expect("read timeout");
    stream.write_all(request.as_bytes()).expect("send request");
    let mut response = String::new();
    stream.read_to_string(&mut response).expect("read response");
    let (head, body) = response
        .split_once("\r\n\r\n")
        .expect("complete HTTP response");
    let code: u16 = head
        .split_whitespace()
        .nth(1)
        .expect("status code")
        .parse()
        .expect("numeric status code");
    (
        code,
        serde_json::from_str(body).expect("JSON response body"),
    )
}

fn new_session(addr: SocketAddr) -> String {
    let (code, created) = exchange(
        addr,
        "POST",
        "/session",
        Some(&json!({
            "capabilities": { "alwaysMatch": { "browserName": "megi" } }
        })),
    );
    assert_eq!(code, 200, "new session failed: {created}");
    assert_eq!(created["value"]["capabilities"]["browserName"], "megi");
    created["value"]["sessionId"]
        .as_str()
        .expect("session id")
        .to_owned()
}

#[test]
fn webdriver_classic_session_navigate_execute_title_and_delete() {
    let endpoint = spawn(0, RenderOptions::default()).expect("spawn webdriver");

    let (code, status) = exchange(endpoint.addr, "GET", "/status", None);
    assert_eq!(code, 200);
    assert_eq!(status["value"]["ready"], true);

    let session = new_session(endpoint.addr);

    let page = "data:text/html,<title>Classic Title</title><h1 id='h'>Hello Classic</h1>";
    let (code, navigated) = exchange(
        endpoint.addr,
        "POST",
        &format!("/session/{session}/url"),
        Some(&json!({ "url": page })),
    );
    assert_eq!(code, 200, "navigate failed: {navigated}");
    assert_eq!(navigated["value"], Value::Null);

    let (code, current) = exchange(
        endpoint.addr,
        "GET",
        &format!("/session/{session}/url"),
        None,
    );
    assert_eq!(code, 200);
    assert!(
        current["value"]
            .as_str()
            .expect("current url")
            .starts_with("data:text/html"),
        "unexpected current url: {current}"
    );

    let (code, title) = exchange(
        endpoint.addr,
        "GET",
        &format!("/session/{session}/title"),
        None,
    );
    assert_eq!(code, 200);
    assert_eq!(title["value"], "Classic Title");

    let (code, doubled) = exchange(
        endpoint.addr,
        "POST",
        &format!("/session/{session}/execute/sync"),
        Some(&json!({ "script": "return 21 * 2", "args": [] })),
    );
    assert_eq!(code, 200, "execute failed: {doubled}");
    assert_eq!(doubled["value"], 42);

    let (code, from_dom) = exchange(
        endpoint.addr,
        "POST",
        &format!("/session/{session}/execute/sync"),
        Some(&json!({
            "script": "return document.getElementById('h').textContent",
            "args": []
        })),
    );
    assert_eq!(code, 200, "execute failed: {from_dom}");
    assert_eq!(from_dom["value"], "Hello Classic");

    let (code, summed) = exchange(
        endpoint.addr,
        "POST",
        &format!("/session/{session}/execute/sync"),
        Some(&json!({
            "script": "return arguments[0] + arguments[1]",
            "args": [40, 2]
        })),
    );
    assert_eq!(code, 200, "execute with args failed: {summed}");
    assert_eq!(summed["value"], 42);

    let (code, rect) = exchange(
        endpoint.addr,
        "GET",
        &format!("/session/{session}/window/rect"),
        None,
    );
    assert_eq!(code, 200);
    assert!(rect["value"]["width"].as_u64().unwrap_or(0) > 0, "{rect}");
    assert!(rect["value"]["height"].as_u64().unwrap_or(0) > 0, "{rect}");

    let (code, deleted) = exchange(
        endpoint.addr,
        "DELETE",
        &format!("/session/{session}"),
        None,
    );
    assert_eq!(code, 200);
    assert_eq!(deleted["value"], Value::Null);

    let (code, gone) = exchange(
        endpoint.addr,
        "GET",
        &format!("/session/{session}/title"),
        None,
    );
    assert_eq!(code, 404, "deleted session must be invalid: {gone}");
    assert_eq!(gone["value"]["error"], "invalid session id");
}

#[test]
fn webdriver_classic_unknown_command_and_method_errors_are_spec_literal() {
    let endpoint = spawn(0, RenderOptions::default()).expect("spawn webdriver");
    let session = new_session(endpoint.addr);

    let (code, unknown) = exchange(
        endpoint.addr,
        "GET",
        &format!("/session/{session}/cookies"),
        None,
    );
    assert_eq!(code, 404, "unknown command: {unknown}");
    assert_eq!(unknown["value"]["error"], "unknown command");
    assert_eq!(unknown["value"]["stacktrace"], "");

    let (code, method) = exchange(
        endpoint.addr,
        "PUT",
        &format!("/session/{session}/url"),
        None,
    );
    assert_eq!(code, 405, "unknown method: {method}");
    assert_eq!(method["value"]["error"], "unknown method");

    let (code, invalid) = exchange(endpoint.addr, "GET", "/session/not-a-session/title", None);
    assert_eq!(code, 404, "invalid session: {invalid}");
    assert_eq!(invalid["value"]["error"], "invalid session id");
}
