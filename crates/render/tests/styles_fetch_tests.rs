#![cfg(feature = "js")]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use megi_render::{RenderOptions, Viewport, render_url};

const STALL: Duration = Duration::from_millis(300);

#[test]
fn stylesheet_latency_is_reported_separately_from_the_cascade() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("address");
    let page = format!(
        "<!doctype html><html><head>\
         <link rel=\"stylesheet\" href=\"http://{address}/slow.css\">\
         <script>document.title = 'ran';</script>\
         </head><body><p>hello</p></body></html>"
    );
    listener
        .set_nonblocking(true)
        .expect("nonblocking listener");
    let done = Arc::new(AtomicBool::new(false));
    let server_done = Arc::clone(&done);
    let handle = std::thread::spawn(move || {
        while !server_done.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut buffer = [0u8; 4096];
                    let _ = stream.read(&mut buffer);
                    let request = String::from_utf8_lossy(&buffer).to_ascii_lowercase();
                    let (content_type, body) = if request.contains("slow.css") {
                        std::thread::sleep(STALL);
                        ("text/css", "p { color: #cc0000; }".to_owned())
                    } else {
                        ("text/html; charset=utf-8", page.clone())
                    };
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.flush();
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let options = RenderOptions {
        viewport: Viewport::new(200, 100).expect("viewport"),
        ..RenderOptions::default()
    };
    let url = format!("http://{address}/page.html");
    let output = render_url(&url, &options).expect("render");
    done.store(true, Ordering::Relaxed);
    let _ = handle.join();

    let timings = output.stats.timings;
    assert!(
        timings.styles_fetch >= STALL,
        "the stalled stylesheet must be charged to styles_fetch, got {:?}",
        timings.styles_fetch
    );
    assert!(
        timings.styles_pre_script < STALL / 2,
        "the cascade must not inherit the origin latency, got {:?}",
        timings.styles_pre_script
    );
    assert!(
        timings
            .styles_pre_script
            .saturating_add(timings.styles_fetch)
            >= STALL,
        "the whole pre-script window stays accounted for ({:?} + {:?})",
        timings.styles_pre_script,
        timings.styles_fetch
    );
}
