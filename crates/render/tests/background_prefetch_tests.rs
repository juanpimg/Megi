//! The background pass fetches its images as one batch (CSS Backgrounds §2.4).
//!
//! A page that references several backgrounds used to pay one round trip per image.
//! The batch is what makes a 12-sprite page finish in the time of one slow request, so
//! this test serves them with a deliberate delay and checks the wall clock stays well
//! below the sequential sum.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use megi_render::{RenderOptions, Viewport, render_url};

const BACKGROUNDS: usize = 6;
const DELAY: Duration = Duration::from_millis(60);

/// Serves every request on its own thread, so a batch overlaps like a real connection
/// pool would.
fn spawn_concurrent_server() -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let address = listener.local_addr().expect("local addr");
    let served = Arc::new(AtomicUsize::new(0));
    let handle = thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let served = Arc::clone(&served);
            thread::spawn(move || {
                let mut head = [0u8; 1024];
                let read = stream.read(&mut head).unwrap_or(0);
                let request = String::from_utf8_lossy(&head[..read]).to_string();
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
                served.fetch_add(1, Ordering::Relaxed);
                if path.ends_with(".png") {
                    thread::sleep(DELAY);
                }
                let body: Vec<u8> = if path == "/" || path == "/page.html" {
                    format!(
                        "<!doctype html><html><body>{}</body></html>",
                        (0..BACKGROUNDS)
                            .map(|index| format!(
                                "<div style=\"width:16px;height:16px;background-image:url(/bg{index}.png)\"></div>"
                            ))
                            .collect::<String>()
                    )
                    .into_bytes()
                } else {
                    // 1x1 transparent PNG.
                    vec![
                        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1,
                        0, 0, 0, 1, 8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 10, 73, 68, 65, 84,
                        120, 156, 99, 0, 1, 0, 0, 5, 0, 1, 13, 10, 45, 180, 0, 0, 0, 0, 73, 69, 78,
                        68, 174, 66, 96, 130,
                    ]
                };
                let content_type = if path.ends_with(".png") {
                    "image/png"
                } else {
                    "text/html; charset=utf-8"
                };
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&body);
                let _ = stream.flush();
            });
        }
    });
    (format!("http://{address}/page.html"), handle)
}

#[test]
fn backgrounds_are_fetched_as_one_batch() {
    let (url, server) = spawn_concurrent_server();
    let options = RenderOptions {
        viewport: Viewport::new(400, 400).expect("viewport"),
        ..RenderOptions::default()
    };
    let started = Instant::now();
    let output = render_url(&url, &options).expect("render page");
    let elapsed = started.elapsed();
    drop(server);

    assert_eq!(
        output.stats.background_images_loaded, BACKGROUNDS,
        "every background must load"
    );
    let sequential = DELAY * BACKGROUNDS as u32;
    assert!(
        elapsed < sequential,
        "the batch must overlap the requests: took {elapsed:?} for {BACKGROUNDS} images of {DELAY:?} each"
    );
}
