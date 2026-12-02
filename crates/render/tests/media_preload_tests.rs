//! `<audio preload="none">` must not download the resource.
//!
//! WHATWG HTML §4.8.11.7: with `preload="none"` the author asks the user agent to avoid
//! fetching the media resource until playback is requested. Fetching it anyway burns the
//! whole body for every player on the page — daringfireball.net lists two podcast MP3s
//! that way and both were downloaded and then rejected by the response-size cap, which
//! also degraded the page to DEGRADADO in `tools/real_site_check.py`.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use megi_render::{RenderOptions, Viewport, render_url};

/// Paths the server was asked for, in arrival order.
type Requests = Arc<Mutex<Vec<String>>>;

#[test]
fn preload_none_does_not_fetch_the_media_resource() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("address");
    let page = "<!doctype html><html><body>\
         <audio src=\"/talk.mp3\" controls preload=\"none\"></audio>\
         <video src=\"/clip.mp4\" controls preload=\" NONE \" poster=\"/cover.png\"></video>\
         </body></html>"
        .to_owned();
    listener
        .set_nonblocking(true)
        .expect("nonblocking listener");
    let requests: Requests = Arc::new(Mutex::new(Vec::new()));
    let done = Arc::new(AtomicBool::new(false));
    let server_done = Arc::clone(&done);
    let server_requests = Arc::clone(&requests);
    let handle = std::thread::spawn(move || {
        while !server_done.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut buffer = [0u8; 4096];
                    let _ = stream.read(&mut buffer);
                    let request = String::from_utf8_lossy(&buffer);
                    let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    server_requests.lock().expect("lock").push(path.clone());
                    let (content_type, body) = if path == "/cover.png" {
                        // A 1x1 PNG: the poster is still fetched with `preload="none"`.
                        (
                            "image/png",
                            vec![
                                0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00,
                                0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
                                0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89,
                                0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63,
                                0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4,
                                0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60,
                                0x82,
                            ],
                        )
                    } else {
                        ("text/html; charset=utf-8", page.clone().into_bytes())
                    };
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.write_all(&body);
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
        viewport: Viewport::new(320, 200).expect("viewport"),
        ..RenderOptions::default()
    };
    let url = format!("http://{address}/page.html");
    let output = render_url(&url, &options).expect("render");
    done.store(true, Ordering::Relaxed);
    let _ = handle.join();

    let seen = requests.lock().expect("lock").clone();
    assert!(
        !seen.iter().any(|path| path == "/talk.mp3"),
        "preload=\"none\" must not fetch the audio, got {seen:?}"
    );
    assert!(
        !seen.iter().any(|path| path == "/clip.mp4"),
        "preload=\" NONE \" (case and whitespace insensitive) must not fetch the video, got {seen:?}"
    );
    assert!(
        seen.iter().any(|path| path == "/cover.png"),
        "the poster is not the media resource and is still loaded, got {seen:?}"
    );
    assert!(
        !output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("skipping media")),
        "no media warning expected, got {:?}",
        output.stats.warnings
    );
}
