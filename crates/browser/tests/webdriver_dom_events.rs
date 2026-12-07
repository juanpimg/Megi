#![forbid(unsafe_code)]
#![cfg(feature = "full")]
//! DOM event dispatch and timer draining in the persistent WebDriver realm.
//!
//! W3C WebDriver §12.4.4 (element click) must fire a real `click` event at the
//! element, and §13.2.1/§13.2.2 scripts must observe `setTimeout` callbacks:
//! WHATWG HTML §8.1.7 timers run on the event loop of the realm between
//! commands. These tests drive the real loopback endpoint, not a mock.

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
    created["value"]["sessionId"]
        .as_str()
        .expect("session id")
        .to_owned()
}

fn navigate(addr: SocketAddr, session: &str, url: &str) {
    let (code, body) = exchange(
        addr,
        "POST",
        &format!("/session/{session}/url"),
        Some(&json!({ "url": url })),
    );
    assert_eq!(code, 200, "navigate failed: {body}");
}

fn execute(addr: SocketAddr, session: &str, script: &str) -> (u16, Value) {
    exchange(
        addr,
        "POST",
        &format!("/session/{session}/execute/sync"),
        Some(&json!({ "script": script, "args": [] })),
    )
}

fn execute_async(addr: SocketAddr, session: &str, script: &str) -> (u16, Value) {
    exchange(
        addr,
        "POST",
        &format!("/session/{session}/execute/async"),
        Some(&json!({ "script": script, "args": [] })),
    )
}

fn find_element(addr: SocketAddr, session: &str, selector: &str) -> String {
    let (code, found) = exchange(
        addr,
        "POST",
        &format!("/session/{session}/element"),
        Some(&json!({ "using": "css selector", "value": selector })),
    );
    assert_eq!(code, 200, "find element failed: {found}");
    found["value"]["element-6066-11e4-a52e-4f735466cecf"]
        .as_str()
        .expect("spec element reference")
        .to_owned()
}

fn click_element(addr: SocketAddr, session: &str, element: &str) {
    let (code, clicked) = exchange(
        addr,
        "POST",
        &format!("/session/{session}/element/{element}/click"),
        Some(&json!({})),
    );
    assert_eq!(code, 200, "element click failed: {clicked}");
}

fn title(addr: SocketAddr, session: &str) -> String {
    let (code, title) = exchange(addr, "GET", &format!("/session/{session}/title"), None);
    assert_eq!(code, 200);
    title["value"].as_str().expect("title string").to_owned()
}

/// W3C WebDriver §12.4.4 + WHATWG DOM §2.9: clicking an element fires a bubbling,
/// cancelable, composed `click` at it, so inline `onclick` and
/// `addEventListener('click', ...)` handlers run in the persistent realm, and a
/// `document.title` write is visible to the next `GET /title`.
#[test]
fn webdriver_element_click_dispatches_dom_click_to_inline_and_listener_handlers() {
    let endpoint = spawn(0, RenderOptions::default()).expect("spawn webdriver");
    let session = new_session(endpoint.addr);
    navigate(
        endpoint.addr,
        &session,
        "data:text/html,<title>Before</title>\
         <button id='b' style='display:block;width:120px;height:40px;margin:0' \
         onclick=\"document.title = 'Inline Clicked'\">Go</button>",
    );
    let button = find_element(endpoint.addr, &session, "#b");

    click_element(endpoint.addr, &session, &button);
    assert_eq!(
        title(endpoint.addr, &session),
        "Inline Clicked",
        "inline onclick must run on element click"
    );

    let (code, registered) = execute(
        endpoint.addr,
        &session,
        "document.getElementById('b').addEventListener('click', function () { \
         window.__listenerClicks = (window.__listenerClicks || 0) + 1; }); return true;",
    );
    assert_eq!(code, 200, "listener script failed: {registered}");
    click_element(endpoint.addr, &session, &button);
    let (code, clicks) = execute(endpoint.addr, &session, "return window.__listenerClicks;");
    assert_eq!(code, 200, "listener observe failed: {clicks}");
    assert_eq!(
        clicks["value"], 1,
        "addEventListener callback must run on element click"
    );
}

/// WHATWG HTML §8.1.7: a `setTimeout` callback scheduled by one script runs on
/// the realm's event loop before a later command observes its effect.
#[test]
fn webdriver_set_timeout_runs_between_commands() {
    let endpoint = spawn(0, RenderOptions::default()).expect("spawn webdriver");
    let session = new_session(endpoint.addr);
    navigate(endpoint.addr, &session, "data:text/html,<h1>Timers</h1>");

    let (code, scheduled) = execute(
        endpoint.addr,
        &session,
        "setTimeout(function () { window.__timerFired = true; }, 0); \
         return typeof window.__timerFired;",
    );
    assert_eq!(code, 200, "schedule script failed: {scheduled}");
    assert_eq!(scheduled["value"], "undefined");

    let (code, fired) = execute(
        endpoint.addr,
        &session,
        "return window.__timerFired === true;",
    );
    assert_eq!(code, 200, "observe script failed: {fired}");
    assert_eq!(fired["value"], true, "timer must run between commands");
}

/// W3C WebDriver §13.2.2: `execute/async` resolves when the callback runs, even
/// when the callback is reached from a `setTimeout` task rather than directly.
#[test]
fn webdriver_execute_async_resolves_from_timer_callback() {
    let endpoint = spawn(0, RenderOptions::default()).expect("spawn webdriver");
    let session = new_session(endpoint.addr);
    navigate(
        endpoint.addr,
        &session,
        "data:text/html,<h1>Async Timer</h1>",
    );

    let (code, resolved) = execute_async(
        endpoint.addr,
        &session,
        "var done = arguments[arguments.length - 1]; \
         setTimeout(function () { done(6 * 7); }, 0);",
    );
    assert_eq!(code, 200, "async timer script failed: {resolved}");
    assert_eq!(resolved["value"], 42);

    // §13.2.2 waits for the callback, so a timer beyond the sync horizon still resolves.
    let (code, later) = execute_async(
        endpoint.addr,
        &session,
        "var done = arguments[arguments.length - 1]; \
         setTimeout(function () { done('later'); }, 1500);",
    );
    assert_eq!(code, 200, "async long timer script failed: {later}");
    assert_eq!(later["value"], "later");
}
