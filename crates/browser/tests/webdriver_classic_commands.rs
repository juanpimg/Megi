#![forbid(unsafe_code)]
#![cfg(feature = "full")]
//! Classic W3C WebDriver command E2E tests over the real loopback endpoint:
//! persistent script realm, element commands, `execute/async` and window
//! management (W3C WebDriver §11–§13), on the same socket as the BiDi upgrade.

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

fn execute(addr: SocketAddr, session: &str, script: &str, args: Value) -> (u16, Value) {
    exchange(
        addr,
        "POST",
        &format!("/session/{session}/execute/sync"),
        Some(&json!({ "script": script, "args": args })),
    )
}

fn execute_async(addr: SocketAddr, session: &str, script: &str, args: Value) -> (u16, Value) {
    exchange(
        addr,
        "POST",
        &format!("/session/{session}/execute/async"),
        Some(&json!({ "script": script, "args": args })),
    )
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

/// W3C WebDriver §13.2.1: `execute/sync` evaluates in the window's realm, so globals set
/// by one command stay visible to the next until navigation replaces the document.
#[test]
fn webdriver_classic_realm_persists_across_scripts_until_navigation() {
    let endpoint = spawn(0, RenderOptions::default()).expect("spawn webdriver");
    let session = new_session(endpoint.addr);
    navigate(
        endpoint.addr,
        &session,
        "data:text/html,<title>Realm</title><h1 id='h'>Persistent</h1>",
    );

    let (code, set) = execute(
        endpoint.addr,
        &session,
        "window.__kept = 41; return window.__kept;",
        json!([]),
    );
    assert_eq!(code, 200, "first script failed: {set}");
    assert_eq!(set["value"], 41);

    let (code, next) = execute(
        endpoint.addr,
        &session,
        "return window.__kept + 1;",
        json!([]),
    );
    assert_eq!(code, 200, "second script failed: {next}");
    assert_eq!(next["value"], 42, "realm must keep window.__kept: {next}");

    // Same data: URL: navigation still replaces the document and drops the realm.
    navigate(
        endpoint.addr,
        &session,
        "data:text/html,<title>Realm</title><h1 id='h'>Persistent</h1>",
    );
    let (code, fresh) = execute(
        endpoint.addr,
        &session,
        "return typeof window.__kept;",
        json!([]),
    );
    assert_eq!(code, 200, "post-navigation script failed: {fresh}");
    assert_eq!(
        fresh["value"], "undefined",
        "navigation must reset the realm"
    );
}

/// W3C WebDriver §12 element commands: find by CSS selector, inspect the element and
/// click it through the shell's own hit-testing (checkbox state, then link navigation).
#[test]
fn webdriver_classic_element_commands_find_click_and_report() {
    let endpoint = spawn(0, RenderOptions::default()).expect("spawn webdriver");
    let session = new_session(endpoint.addr);
    navigate(
        endpoint.addr,
        &session,
        "data:text/html,<body style='margin:0;padding:0'>\
         <input id='box' type='checkbox' style='display:block;width:40px;height:20px;margin:0'>\
         <a id='lnk' href='data:text/html,<h1>After Click</h1>' \
            style='display:block;width:80px;height:20px;margin:0'>Go</a></body>",
    );
    let element_key = "element-6066-11e4-a52e-4f735466cecf";

    let (code, found) = exchange(
        endpoint.addr,
        "POST",
        &format!("/session/{session}/element"),
        Some(&json!({ "using": "css selector", "value": "#box" })),
    );
    assert_eq!(code, 200, "find element failed: {found}");
    let checkbox = found["value"][element_key]
        .as_str()
        .expect("spec element reference")
        .to_owned();

    let (code, name) = exchange(
        endpoint.addr,
        "GET",
        &format!("/session/{session}/element/{checkbox}/name"),
        None,
    );
    assert_eq!(code, 200);
    assert_eq!(name["value"], "INPUT");

    let (code, kind) = exchange(
        endpoint.addr,
        "GET",
        &format!("/session/{session}/element/{checkbox}/attribute/type"),
        None,
    );
    assert_eq!(code, 200);
    assert_eq!(kind["value"], "checkbox");

    let (code, rect) = exchange(
        endpoint.addr,
        "GET",
        &format!("/session/{session}/element/{checkbox}/rect"),
        None,
    );
    assert_eq!(code, 200);
    assert!(
        rect["value"]["width"].as_f64().unwrap_or(0.0) > 0.0,
        "{rect}"
    );
    assert!(
        rect["value"]["height"].as_f64().unwrap_or(0.0) > 0.0,
        "{rect}"
    );

    let (code, displayed) = exchange(
        endpoint.addr,
        "GET",
        &format!("/session/{session}/element/{checkbox}/displayed"),
        None,
    );
    assert_eq!(code, 200);
    assert_eq!(displayed["value"], true);

    let (code, before) = exchange(
        endpoint.addr,
        "GET",
        &format!("/session/{session}/element/{checkbox}/property/checked"),
        None,
    );
    assert_eq!(code, 200);
    assert_eq!(before["value"], false);

    let (code, clicked) = exchange(
        endpoint.addr,
        "POST",
        &format!("/session/{session}/element/{checkbox}/click"),
        Some(&json!({})),
    );
    assert_eq!(code, 200, "element click failed: {clicked}");
    let (code, after) = exchange(
        endpoint.addr,
        "GET",
        &format!("/session/{session}/element/{checkbox}/property/checked"),
        None,
    );
    assert_eq!(code, 200);
    assert_eq!(after["value"], true, "click must toggle the checkbox");

    let (code, link) = exchange(
        endpoint.addr,
        "POST",
        &format!("/session/{session}/element"),
        Some(&json!({ "using": "css selector", "value": "#lnk" })),
    );
    assert_eq!(code, 200, "find link failed: {link}");
    let anchor = link["value"][element_key]
        .as_str()
        .expect("link element reference")
        .to_owned();
    let (code, text) = exchange(
        endpoint.addr,
        "GET",
        &format!("/session/{session}/element/{anchor}/text"),
        None,
    );
    assert_eq!(code, 200);
    assert_eq!(text["value"], "Go");
    let (code, clicked) = exchange(
        endpoint.addr,
        "POST",
        &format!("/session/{session}/element/{anchor}/click"),
        Some(&json!({})),
    );
    assert_eq!(code, 200, "link click failed: {clicked}");
    let (code, landed) = execute(
        endpoint.addr,
        &session,
        "return document.querySelector('h1').textContent;",
        json!([]),
    );
    assert_eq!(code, 200, "post-click script failed: {landed}");
    assert_eq!(landed["value"], "After Click");

    // Navigation dropped the document, so the old handle is stale (W3C WebDriver §12).
    let (code, stale) = exchange(
        endpoint.addr,
        "GET",
        &format!("/session/{session}/element/{checkbox}/name"),
        None,
    );
    assert_eq!(code, 404, "stale element: {stale}");
    assert_eq!(stale["value"]["error"], "stale element reference");
}

/// W3C WebDriver §13.2.2: the callback appended to the script's arguments is the command
/// result; promise reactions run because the realm drains microtasks after each eval.
#[test]
fn webdriver_classic_execute_async_callback_and_microtasks() {
    let endpoint = spawn(0, RenderOptions::default()).expect("spawn webdriver");
    let session = new_session(endpoint.addr);
    navigate(endpoint.addr, &session, "data:text/html,<h1>Async</h1>");

    let (code, direct) = execute_async(
        endpoint.addr,
        &session,
        "var done = arguments[arguments.length - 1]; done(6 * 7);",
        json!([]),
    );
    assert_eq!(code, 200, "direct callback failed: {direct}");
    assert_eq!(direct["value"], 42);

    let (code, promised) = execute_async(
        endpoint.addr,
        &session,
        "var done = arguments[arguments.length - 1]; \
         Promise.resolve(40).then(function (value) { done(value + 2); });",
        json!([]),
    );
    assert_eq!(code, 200, "promise callback failed: {promised}");
    assert_eq!(promised["value"], 42);

    let (code, with_args) = execute_async(
        endpoint.addr,
        &session,
        "var done = arguments[arguments.length - 1]; \
         done(arguments[0] + arguments[1]);",
        json!([40, 2]),
    );
    assert_eq!(code, 200, "argument callback failed: {with_args}");
    assert_eq!(with_args["value"], 42);
}

/// W3C WebDriver §11 window commands: handles lists every open context, `window/new`
/// allocates one and switching makes it current.
#[test]
fn webdriver_classic_window_handles_new_and_switch() {
    let endpoint = spawn(0, RenderOptions::default()).expect("spawn webdriver");
    let session = new_session(endpoint.addr);

    let (code, handles) = exchange(
        endpoint.addr,
        "GET",
        &format!("/session/{session}/window/handles"),
        None,
    );
    assert_eq!(code, 200);
    let first = handles["value"][0]
        .as_str()
        .expect("first handle")
        .to_owned();

    let (code, created) = exchange(
        endpoint.addr,
        "POST",
        &format!("/session/{session}/window/new"),
        Some(&json!({ "type": "tab" })),
    );
    assert_eq!(code, 200, "new window failed: {created}");
    let second = created["value"]["handle"]
        .as_str()
        .expect("new handle")
        .to_owned();
    assert_ne!(second, first);
    assert_eq!(created["value"]["type"], "tab");

    let (code, handles) = exchange(
        endpoint.addr,
        "GET",
        &format!("/session/{session}/window/handles"),
        None,
    );
    assert_eq!(code, 200);
    assert_eq!(handles["value"].as_array().map(Vec::len), Some(2));

    let (code, switched) = exchange(
        endpoint.addr,
        "POST",
        &format!("/session/{session}/window"),
        Some(&json!({ "handle": second })),
    );
    assert_eq!(code, 200, "switch failed: {switched}");
    let (code, current) = exchange(
        endpoint.addr,
        "GET",
        &format!("/session/{session}/window"),
        None,
    );
    assert_eq!(code, 200);
    assert_eq!(current["value"], second);
}
