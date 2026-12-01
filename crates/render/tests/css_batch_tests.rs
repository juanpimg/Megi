//! Top-level `<link rel=stylesheet>` transfers must be a bounded wave, not one TTFB
//! after another. The cascade order is still declaration order; only the transfers overlap.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use megi_render::{RenderOptions, Viewport, render_url};

const LATENCY: Duration = Duration::from_millis(120);

fn page() -> String {
    let mut html = String::from("<!doctype html><html><head>");
    for index in 0..4 {
        html.push_str(&format!("<link rel=\"stylesheet\" href=\"/s{index}.css\">"));
    }
    html.push_str("</head><body><p>batch</p></body></html>");
    html
}

fn css(index: usize) -> String {
    format!("body{{margin:{index}px;background:#fff}}p{{color:#000}}")
}

fn page_with_imports() -> String {
    "<!doctype html><html><head><link rel=\"stylesheet\" href=\"/main.css\"></head>\
     <body><p>imports</p></body></html>"
        .to_owned()
}

fn main_with_imports() -> String {
    let mut css = String::new();
    for index in 0..4 {
        css.push_str(&format!("@import \"/i{index}.css\";"));
    }
    css.push_str("p{line-height:1.2}");
    css
}

struct Server {
    port: u16,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Server {
    fn start(html: String) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        listener.set_nonblocking(true).expect("nonblocking");
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            let mut workers = Vec::new();
            while !thread_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let html = html.clone();
                        workers.push(thread::spawn(move || answer(stream, &html)));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => panic!("accept: {error}"),
                }
            }
            for worker in workers {
                worker.join().expect("worker");
            }
        });
        Self {
            port,
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            handle.join().expect("server");
        }
    }
}

fn answer(mut stream: TcpStream, html: &str) {
    let mut request = [0u8; 4096];
    let read = stream.read(&mut request).unwrap_or(0);
    let head = String::from_utf8_lossy(&request[..read]).to_string();
    let path = head.split_whitespace().nth(1).unwrap_or("/");
    if path == "/main.css" {
        thread::sleep(LATENCY);
        let body = main_with_imports();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/css\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(response.as_bytes());
    } else if let Some(index) = path
        .strip_prefix("/s")
        .or_else(|| path.strip_prefix("/i"))
        .and_then(|rest| rest.strip_suffix(".css"))
        .and_then(|index| index.parse::<usize>().ok())
    {
        thread::sleep(LATENCY);
        let body = css(index);
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/css\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(response.as_bytes());
    } else {
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        let _ = stream.write_all(response.as_bytes());
    }
}

#[test]
fn four_stylesheets_load_in_one_wave() {
    let server = Server::start(page());
    let url = format!("http://127.0.0.1:{}/index.html", server.port);
    let options = RenderOptions {
        viewport: Viewport::new(800, 600).expect("viewport"),
        ..RenderOptions::default()
    };
    let started = Instant::now();
    let output = render_url(&url, &options).expect("render");
    let elapsed = started.elapsed();
    assert_eq!(output.stats.external_stylesheets, 4);
    assert!(
        output.stats.css_bytes > 0,
        "warnings: {:?}",
        output.stats.warnings
    );
    // Serial fetching costs 4 * LATENCY; the wave costs one. Leave room for parsing and
    // the debug test build while still failing the old one-at-a-time path.
    assert!(
        output.stats.timings.styles_pre_script < LATENCY * 2,
        "styles_pre_script {:?} should be one wave, total render {elapsed:?}",
        output.stats.timings.styles_pre_script
    );
}

#[test]
fn four_direct_imports_load_in_one_wave() {
    let server = Server::start(page_with_imports());
    let url = format!("http://127.0.0.1:{}/index.html", server.port);
    let options = RenderOptions {
        viewport: Viewport::new(800, 600).expect("viewport"),
        ..RenderOptions::default()
    };
    let started = Instant::now();
    let output = render_url(&url, &options).expect("render");
    let elapsed = started.elapsed();
    assert_eq!(output.stats.external_stylesheets, 1);
    assert!(
        output.stats.css_bytes > 0,
        "warnings: {:?}",
        output.stats.warnings
    );
    // main.css (1 TTFB) followed by four imports in one wave (1 TTFB); the serial
    // path costs five TTFBs.
    assert!(
        output.stats.timings.styles_pre_script < LATENCY * 3,
        "@import wave took {:?}, total render {elapsed:?}",
        output.stats.timings.styles_pre_script
    );
}
