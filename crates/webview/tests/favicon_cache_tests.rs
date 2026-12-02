//! Tab icons are fetched once per origin: reloading a page must not re-download its icon.
//!
//! The server is a loopback listener on an ephemeral port; it logs every request path so the
//! test can assert on what actually crossed the socket (no mocks, no sleeps).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use megi_webview::{WebView, WebViewOptions};

/// Serves `page.html` and `favicon.ico`, logging each request path.
fn spawn_server(log: Arc<Mutex<Vec<String>>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let address = listener.local_addr().expect("address");
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut request = Vec::new();
            let mut buffer = [0u8; 1024];
            while let Ok(read) = stream.read(&mut buffer) {
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            let path = String::from_utf8_lossy(&request)
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/")
                .to_owned();
            log.lock().expect("log").push(path.clone());
            let (status, content_type, body): (&str, &str, Vec<u8>) = if path
                .ends_with("favicon.ico")
            {
                let mut png = Vec::new();
                png.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
                ("200 OK", "image/png", png)
            } else {
                (
                    "200 OK",
                    "text/html; charset=utf-8",
                    b"<!doctype html><html><head><title>t</title></head><body><p>x</p></body></html>"
                        .to_vec(),
                )
            };
            let header = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&body);
            let _ = stream.flush();
        }
    });
    format!("http://{address}/page.html")
}

#[test]
fn reloading_a_page_reuses_the_cached_icon() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let url = spawn_server(Arc::clone(&log));
    let mut view = WebView::new(WebViewOptions::new(640, 480).expect("viewport")).expect("view");
    view.load(&url).expect("first load");
    let first = view.favicon().expect("first icon");
    view.load(&url).expect("second load");
    let second = view.favicon().expect("second icon");
    assert_eq!(
        first, second,
        "the same origin must decode to the same icon"
    );
    let icon_requests = log
        .lock()
        .expect("log")
        .iter()
        .filter(|path| path.ends_with("favicon.ico"))
        .count();
    assert_eq!(
        icon_requests, 1,
        "the icon must be fetched once per origin, saw {icon_requests} requests"
    );
}
