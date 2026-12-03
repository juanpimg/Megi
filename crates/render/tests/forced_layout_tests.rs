//! Forced synchronous layout for the measurement APIs (CSSOM View §3.3).
//!
//! A library that inserts a node and measures it in the same task — DataTables computes its
//! column widths exactly that way — must see the element it just created. A provider that
//! answers from a snapshot taken before scripting measured zero for every such node, so
//! every measurement-driven widget collapsed.

#![cfg(feature = "js")]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use megi_render::{RenderOptions, ScriptingMode, Viewport, render_url};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|path| path.parent())
        .expect("workspace root")
        .join("tests/fixtures/render")
        .join(name)
}

fn text_of(output: &megi_render::RenderOutput, id: &str) -> String {
    let document = &output.document;
    document
        .get_element_by_id(id)
        .map(|node| document.text_content(node))
        .unwrap_or_default()
}

fn render(name: &str) -> megi_render::RenderOutput {
    let path = fixture(name);
    let options = RenderOptions {
        viewport: Viewport::new(600, 300).expect("viewport"),
        scripting: ScriptingMode::Enabled,
        no_network: true,
        ..RenderOptions::default()
    };
    render_url(&format!("file://{}", path.display()), &options).expect("render")
}

#[test]
fn an_element_inserted_and_measured_in_one_task_has_geometry() {
    let output = render("forced_layout_measurement.html");
    assert_eq!(
        text_of(&output, "box"),
        "250x30",
        "an inserted node must be measurable in the same task: {:#?}",
        output.stats.warnings
    );
    assert_eq!(
        text_of(&output, "late"),
        "180",
        "a second inserted node is measurable as well: {:#?}",
        output.stats.warnings
    );
    assert_eq!(
        text_of(&output, "style"),
        "137>91",
        "a style change is visible to the next measurement: {:#?}",
        output.stats.warnings
    );
}

#[test]
fn a_script_sees_an_images_intrinsic_size_on_the_first_render() {
    // CSSOM View §3.3: a script that measures an <img> before the resource stage must see
    // its decoded intrinsic dimensions, not the HTML default of 300x150 (WHATWG HTML §4.8.4.3).
    let (width, height) = (120u32, 40u32);
    let rgba = vec![0xffu8; (width * height * 4) as usize];
    let png = megi_raster::encode_rgba(width, height, &rgba);

    let image_listener = TcpListener::bind("127.0.0.1:0").expect("bind image");
    let image_port = image_listener.local_addr().expect("addr").port();
    let stop = Arc::new(AtomicBool::new(false));
    let image_stop = Arc::clone(&stop);
    let image_server = thread::spawn(move || {
        image_listener
            .set_nonblocking(true)
            .expect("nonblocking image listener");
        while !image_stop.load(Ordering::SeqCst) {
            match image_listener.accept() {
                Ok((mut stream, _)) => {
                    let mut request = [0u8; 1024];
                    let _ = stream.read(&mut request);
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nCache-Control: max-age=60\r\nConnection: close\r\n\r\n",
                        png.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&png);
                    let _ = stream.flush();
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                }
                Err(_) => break,
            }
        }
    });

    let page_listener = TcpListener::bind("127.0.0.1:0").expect("bind page");
    let page_url = format!(
        "http://{}/page.html",
        page_listener.local_addr().expect("addr")
    );
    let page = format!(
        "<!doctype html><html><body>\
         <img id=pic src=\"http://127.0.0.1:{image_port}/pic.png\">\
         <pre id=out>pending</pre><script>\
         var r = document.getElementById('pic').getBoundingClientRect();\
         document.getElementById('out').textContent = Math.round(r.width) + 'x' + Math.round(r.height);\
         </script></body></html>"
    );
    let page_server = thread::spawn(move || {
        let Ok((mut stream, _)) = page_listener.accept() else {
            return;
        };
        let mut request = [0u8; 1024];
        let _ = stream.read(&mut request);
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            page.len(),
            page
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    });

    let options = RenderOptions {
        viewport: Viewport::new(600, 300).expect("viewport"),
        scripting: ScriptingMode::Enabled,
        no_network: false,
        ..RenderOptions::default()
    };
    let output = render_url(&page_url, &options).expect("render");
    stop.store(true, Ordering::SeqCst);
    image_server.join().expect("image server");
    page_server.join().expect("page server");

    assert_eq!(
        text_of(&output, "out"),
        "120x40",
        "a script must measure the decoded intrinsic size: {:#?}",
        output.stats.warnings
    );
}
