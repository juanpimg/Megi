#![forbid(unsafe_code)]
#![cfg(feature = "full")]
//! Long-running WebDriver serve mode E2E over the real `megi-native` binary.
//!
//! wptrunner starts the shell once per test run and expects the WebDriver
//! endpoint to stay reachable for the whole run. These tests spawn the binary
//! on an ephemeral loopback port, drive a full classic session (POST /session,
//! navigate, execute, DELETE) and then open a second session to prove the
//! process kept serving instead of exiting after one render.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// Kills the served process when the test ends, panic or not.
struct ServeProcess(Child);

impl Drop for ServeProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Reserves an ephemeral loopback port (bound then released for the child).
fn free_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("reserve port");
    listener.local_addr().expect("local addr").port()
}

fn spawn_serve(port: u16, explicit: bool) -> ServeProcess {
    let mut command = Command::new(env!("CARGO_BIN_EXE_megi-native"));
    command.arg("--webdriver-bidi-port").arg(port.to_string());
    if explicit {
        command.arg("--webdriver-serve");
    }
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn megi-native");
    let process = ServeProcess(child);
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return process;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("megi-native did not listen on 127.0.0.1:{port}");
}

/// Sends one HTTP/1.1 request and parses `(status, JSON body)`.
fn exchange(port: u16, method: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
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

fn new_session(port: u16) -> String {
    let (code, created) = exchange(
        port,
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

/// Drives one whole session: navigate, execute, DELETE.
fn drive_session(port: u16) {
    let session = new_session(port);
    let page = "data:text/html,<title>Serve Mode</title><h1 id='h'>alive</h1>";
    let (code, navigated) = exchange(
        port,
        "POST",
        &format!("/session/{session}/url"),
        Some(&json!({ "url": page })),
    );
    assert_eq!(code, 200, "navigate failed: {navigated}");
    let (code, executed) = exchange(
        port,
        "POST",
        &format!("/session/{session}/execute/sync"),
        Some(&json!({ "script": "return document.title", "args": [] })),
    );
    assert_eq!(code, 200, "execute failed: {executed}");
    assert_eq!(executed["value"], "Serve Mode");
    let (code, deleted) = exchange(port, "DELETE", &format!("/session/{session}"), None);
    assert_eq!(code, 200, "delete failed: {deleted}");
}

#[test]
fn webdriver_serve_mode_stays_up_across_sessions() {
    let port = free_port();
    let _process = spawn_serve(port, true);

    let (code, status) = exchange(port, "GET", "/status", None);
    assert_eq!(code, 200);
    assert_eq!(status["value"]["ready"], true);

    drive_session(port);
    // The endpoint survived DELETE /session: a second runner session succeeds.
    drive_session(port);
}

#[test]
fn webdriver_port_alone_implies_serve_mode() {
    // The wptrunner product launches with just `--webdriver-bidi-port`.
    let port = free_port();
    let _process = spawn_serve(port, false);
    let (code, status) = exchange(port, "GET", "/status", None);
    assert_eq!(code, 200);
    assert_eq!(status["value"]["ready"], true);
    drive_session(port);
}
