#![cfg(feature = "js")]
//! Speculative preload wiring: subresources are fetched once, early, in one batch per
//! kind, and the rendered output stays byte-identical with the option disabled.
//!
//! WHATWG HTML §13.2.7 ("The end"): a preload scanner may start fetching `<script src>`,
//! `<link rel=stylesheet>` and `<img src>` before the tree builder reaches them. The
//! speculative responses land in the loader's HTTP cache, so the later stages must find
//! them there instead of issuing a second request for the same URL.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use megi_render::{RenderOptions, Viewport, render_url};

/// How long the stylesheet endpoint stalls, so the acquisition window is observable.
#[cfg_attr(not(feature = "js"), allow(dead_code))] // stall tests are js-gated
const STALL: Duration = Duration::from_millis(250);

/// 1x1 transparent PNG (the same literal the background-prefetch test serves).
const PX_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 31, 21, 196, 137, 0, 0, 0, 10, 73, 68, 65, 84, 120, 156, 99, 0, 1, 0, 0, 5, 0, 1, 13, 10,
    45, 180, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

struct Server {
    base: String,
    counts: Arc<Mutex<HashMap<String, usize>>>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Server {
    /// Serves `page` at `/page.html` plus a stylesheet (stalled by `css_stall`), a script
    /// and an image, counting every request per path.
    fn start(page: &str, css_stall: Duration) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener.set_nonblocking(true).expect("nonblocking");
        let address = listener.local_addr().expect("address");
        let counts = Arc::new(Mutex::new(HashMap::new()));
        let shared_counts = Arc::clone(&counts);
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let page = page.to_owned();
        let handle = thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let counts = Arc::clone(&shared_counts);
                        let page = page.clone();
                        thread::spawn(move || answer(stream, &page, css_stall, &counts));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base: format!("http://{address}"),
            counts,
            stop,
            handle: Some(handle),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    fn counts(&self) -> HashMap<String, usize> {
        self.counts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn answer(
    mut stream: TcpStream,
    page: &str,
    css_stall: Duration,
    counts: &Mutex<HashMap<String, usize>>,
) {
    let mut request = [0u8; 4096];
    let read = stream.read(&mut request).unwrap_or(0);
    let head = String::from_utf8_lossy(&request[..read]);
    let path = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
    if let Ok(mut counts) = counts.lock() {
        *counts.entry(path.clone()).or_insert(0) += 1;
    }
    let (content_type, body): (&str, Vec<u8>) = match path.as_str() {
        "/style.css" => {
            thread::sleep(css_stall);
            (
                "text/css",
                b"body { background: rgb(240, 240, 240); }".to_vec(),
            )
        }
        "/app.js" => (
            "application/javascript",
            b"document.title = 'preloaded';".to_vec(),
        ),
        "/img.png" => ("image/png", PX_PNG.to_vec()),
        _ => ("text/html; charset=utf-8", page.as_bytes().to_vec()),
    };
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(&body);
    let _ = stream.flush();
}

fn page() -> &'static str {
    "<!doctype html><html><head><link rel=\"stylesheet\" href=\"/style.css\">\
     <script src=\"/app.js\"></script></head>\
     <body><img src=\"/img.png\" width=\"16\" height=\"16\"><p>preload</p></body></html>"
}

fn options() -> RenderOptions {
    RenderOptions {
        viewport: Viewport::new(400, 300).expect("viewport"),
        ..RenderOptions::default()
    }
}

#[cfg(feature = "js")]
#[test]
fn preloaded_subresources_are_fetched_exactly_once() {
    let server = Server::start(page(), Duration::ZERO);
    let mut with_preload_options = options();
    with_preload_options.speculative_preload = true;
    let output = render_url(&server.url("/page.html"), &with_preload_options).expect("render");
    assert_eq!(
        output.stats.images_loaded, 1,
        "warnings: {:?}",
        output.stats.warnings
    );
    assert_eq!(output.stats.external_stylesheets, 1);
    let counts = server.counts();
    for path in ["/style.css", "/app.js", "/img.png"] {
        assert_eq!(
            counts.get(path),
            Some(&1),
            "{path} must be requested once (preload + cache hit, not twice): {counts:?}"
        );
    }
}

#[cfg(feature = "js")]
#[test]
fn preload_keeps_the_render_byte_identical() {
    let server = Server::start(page(), Duration::ZERO);
    let url = server.url("/page.html");
    let mut with_options = options();
    with_options.speculative_preload = true;
    let with_preload = render_url(&url, &with_options).expect("preload render");
    let mut without_options = options();
    without_options.speculative_preload = false;
    let without_preload = render_url(&url, &without_options).expect("baseline render");

    assert_eq!(
        with_preload.png, without_preload.png,
        "PNG bytes must be identical with and without speculative preload"
    );
    assert_eq!(with_preload.pixmap.pixels, without_preload.pixmap.pixels);
    assert_eq!(
        with_preload.stats.images_loaded,
        without_preload.stats.images_loaded
    );
    assert_eq!(
        with_preload.stats.external_stylesheets,
        without_preload.stats.external_stylesheets
    );
    assert_eq!(with_preload.stats.warnings, without_preload.stats.warnings);

    // Each render has its own loader, so every subresource is fetched once per render.
    let counts = server.counts();
    for path in ["/style.css", "/app.js", "/img.png"] {
        assert_eq!(
            counts.get(path),
            Some(&2),
            "{path} once per render: {counts:?}"
        );
    }
}

#[cfg(feature = "js")]
#[test]
fn preload_moves_stylesheet_acquisition_out_of_the_pre_script_window() {
    // The pre-script pass reports its own cascade work as `styles_pre_script` and the
    // loader wait as `styles_fetch` (see styles_fetch_tests). With preload the sheet is
    // already cached when that pass runs, so the origin latency leaves the window.
    let server = Server::start(page(), STALL);
    let url = server.url("/page.html");

    let mut with_options = options();
    with_options.speculative_preload = true;
    let with_preload = render_url(&url, &with_options).expect("preload render");
    assert!(
        with_preload.stats.timings.styles_fetch < STALL / 2,
        "a preloaded sheet must be a cache hit in the pre-script pass, got {:?}",
        with_preload.stats.timings.styles_fetch
    );

    let mut without_options = options();
    without_options.speculative_preload = false;
    let without_preload = render_url(&url, &without_options).expect("baseline render");
    assert!(
        without_preload.stats.timings.styles_fetch >= STALL,
        "without preload the stalled sheet is acquired in the pre-script pass, got {:?}",
        without_preload.stats.timings.styles_fetch
    );
}
