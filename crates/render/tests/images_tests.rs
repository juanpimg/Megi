//! `<img>` end-to-end tests for the render pipeline (WP-5.7).
//!
//! Network tests use a tiny one-shot `TcpListener` loopback server (no external
//! network); the offline fixture test renders `tests/fixtures/render/images.html`
//! from `file:` URLs.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use megi_render::{RenderOptions, Viewport, render_url};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/render")
}

fn fixture_bytes(name: &str) -> Vec<u8> {
    std::fs::read(fixture_dir().join(name)).expect("fixture asset")
}

fn file_url(path: &Path) -> String {
    format!("file://{}", path.display())
}

fn options() -> RenderOptions {
    RenderOptions {
        viewport: Viewport::new(800, 600).expect("viewport"),
        ..RenderOptions::default()
    }
}

fn count_color(pixmap: &megi_paint::Pixmap, color: megi_css::Color) -> usize {
    pixmap
        .pixels
        .iter()
        .filter(|pixel| **pixel == color)
        .count()
}

/// Counts ink pixels (anything clearly darker than white); used to prove that a
/// broken image's `alt` text was laid out and painted instead of a placeholder box.
fn count_ink(pixmap: &megi_paint::Pixmap) -> usize {
    pixmap
        .pixels
        .iter()
        .filter(|pixel| pixel.a > 0 && pixel.r < 128 && pixel.g < 128 && pixel.b < 128)
        .count()
}

/// Minimal loopback HTTP server for exactly `expected` connections.
struct TestServer {
    base: String,
    handle: Option<std::thread::JoinHandle<()>>,
}

#[derive(Clone)]
struct Response {
    status: u16,
    content_type: &'static str,
    body: Vec<u8>,
}

impl Response {
    fn ok(content_type: &'static str, body: Vec<u8>) -> Self {
        Self {
            status: 200,
            content_type,
            body,
        }
    }
    fn not_found() -> Self {
        Self {
            status: 404,
            content_type: "text/plain",
            body: b"not found".to_vec(),
        }
    }
}

impl TestServer {
    fn spawn(routes: HashMap<String, Response>, expected: usize) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener
            .set_nonblocking(true)
            .expect("set nonblocking listener");
        let address = listener.local_addr().expect("local addr");
        let routes = Arc::new(routes);
        let handle = std::thread::spawn(move || {
            let mut served = 0usize;
            let deadline = Instant::now() + Duration::from_secs(10);
            while served < expected && Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let path = read_request_path(&mut stream).unwrap_or_default();
                        let response = routes
                            .get(&path)
                            .cloned()
                            .unwrap_or_else(Response::not_found);
                        write_response(&mut stream, &response);
                        served += 1;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base: format!("http://{address}"),
            handle: Some(handle),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn read_request_path(stream: &mut TcpStream) -> std::io::Result<String> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut buffer = [0u8; 4096];
    let read = stream.read(&mut buffer)?;
    let request = String::from_utf8_lossy(&buffer[..read]);
    let path = request
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("/")
        .to_string();
    Ok(path)
}

fn write_response(stream: &mut TcpStream, response: &Response) {
    let headers = format!(
        "HTTP/1.1 {} OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        response.status,
        response.content_type,
        response.body.len()
    );
    let _ = stream.write_all(headers.as_bytes());
    let _ = stream.write_all(&response.body);
    let _ = stream.flush();
}

#[test]
fn test_fixture_image_is_loaded_layouted_and_painted() {
    let url = file_url(&fixture_dir().join("images.html"));
    let output = render_url(&url, &options()).expect("render fixture");

    assert_eq!(output.stats.images_loaded, 1, "one PNG image loaded");
    assert_eq!(output.stats.images_failed, 1, "one missing image");
    assert!(output.stats.image_bytes > 0, "image bytes accounted");
    assert!(
        output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("image")),
        "missing image must warn: {:?}",
        output.stats.warnings
    );

    // The 4x4 PNG has red/green/blue/magenta quadrants; bilinear scaling to
    // 40x40 keeps solid interiors of each quadrant.
    let red = count_color(&output.pixmap, megi_css::Color::new(255, 0, 0, 255));
    let green = count_color(&output.pixmap, megi_css::Color::new(0, 255, 0, 255));
    let blue = count_color(&output.pixmap, megi_css::Color::new(0, 0, 255, 255));
    let magenta = count_color(&output.pixmap, megi_css::Color::new(255, 0, 255, 255));
    for (name, count) in [
        ("red", red),
        ("green", green),
        ("blue", blue),
        ("magenta", magenta),
    ] {
        assert!(count > 100, "{name} quadrant must paint, got {count} px");
    }
    // The missing image is a *broken* image: Chrome flows its `alt` text into the
    // line and paints no placeholder box (WHATWG HTML §4.8.4.3).
    // Glyph antialiasing on a white background can produce the odd pixel that
    // equals the placeholder grey exactly; a real placeholder box is hundreds of
    // pixels (20x20) or tens of thousands (300x150).
    let placeholder = count_color(&output.pixmap, megi_paint::IMAGE_PLACEHOLDER);
    assert!(
        placeholder < 100,
        "a broken image must not paint the placeholder box, got {placeholder} px"
    );
    assert!(
        count_ink(&output.pixmap) > 50,
        "the alt text must be laid out and painted"
    );
    assert!(output.png.len() > 1000);
}

#[test]
fn test_http_image_is_fetched_and_painted() {
    let page = "<!doctype html><html><body style=\"margin:0\">\
                <img src=\"/img.png\" style=\"width:40px;height:40px\"></body></html>";
    let mut routes = HashMap::new();
    routes.insert(
        "/page.html".to_string(),
        Response::ok("text/html", page.as_bytes().to_vec()),
    );
    routes.insert(
        "/img.png".to_string(),
        Response::ok("image/png", fixture_bytes("assets/px.png")),
    );
    let server = TestServer::spawn(routes, 2);

    let output = render_url(&server.url("/page.html"), &options()).expect("render page");
    assert_eq!(output.stats.images_loaded, 1);
    assert_eq!(output.stats.images_failed, 0);
    // The process-wide RSS budget is noise when the suite runs in parallel.
    let warnings: Vec<&str> = output
        .stats
        .warnings
        .iter()
        .map(String::as_str)
        .filter(|warning| !warning.starts_with("performance budget: peak RSS"))
        .collect();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(count_color(&output.pixmap, megi_css::Color::RED) > 100);
}

#[test]
fn test_missing_http_image_warns_and_renders_its_alt_text() {
    let page = "<!doctype html><html><body style=\"margin:0\">\
                <img src=\"/missing.png\" alt=\"Missing logo\"></body></html>";
    let mut routes = HashMap::new();
    routes.insert(
        "/page.html".to_string(),
        Response::ok("text/html", page.as_bytes().to_vec()),
    );
    let server = TestServer::spawn(routes, 2);

    let output = render_url(&server.url("/page.html"), &options()).expect("render page");
    assert_eq!(output.stats.images_loaded, 0);
    assert_eq!(output.stats.images_failed, 1);
    assert!(
        output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("image") && warning.contains("404"))
            || output
                .stats
                .warnings
                .iter()
                .any(|warning| warning.contains("skipping image")),
        "{:?}",
        output.stats.warnings
    );
    // Glyph antialiasing on a white background can produce the odd pixel that
    // equals the placeholder grey exactly; a real placeholder box is hundreds of
    // pixels (20x20) or tens of thousands (300x150).
    let placeholder = count_color(&output.pixmap, megi_paint::IMAGE_PLACEHOLDER);
    assert!(
        placeholder < 100,
        "a broken image must not paint the placeholder box, got {placeholder} px"
    );
    assert!(count_ink(&output.pixmap) > 20, "the alt text must paint");
}

#[test]
fn test_unsupported_webp_image_is_a_warning_not_an_error() {
    // A well-formed VP8 lossy chunk: detected but outside the decoded VP8L subset.
    let webp = b"RIFF\x0c\0\0\0WEBPVP8 \0\0\0\0".to_vec();
    let page = "<!doctype html><html><body style=\"margin:0\">\
                <img src=\"/photo.webp\" alt=\"Photo\"></body></html>";
    let mut routes = HashMap::new();
    routes.insert(
        "/page.html".to_string(),
        Response::ok("text/html", page.as_bytes().to_vec()),
    );
    routes.insert("/photo.webp".to_string(), Response::ok("image/webp", webp));
    let server = TestServer::spawn(routes, 2);

    let output =
        render_url(&server.url("/page.html"), &options()).expect("unsupported is not fatal");
    assert_eq!(output.stats.images_failed, 1);
    assert!(
        output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("WebP") && warning.contains("lossy")),
        "{:?}",
        output.stats.warnings
    );
    let placeholder = count_color(&output.pixmap, megi_paint::IMAGE_PLACEHOLDER);
    assert!(
        placeholder < 100,
        "an unsupported image is broken, not a placeholder, got {placeholder} px"
    );
    assert!(count_ink(&output.pixmap) > 20, "the alt text must paint");
}

#[test]
fn test_no_network_skips_http_images_with_a_warning() {
    let page = "<!doctype html><html><body style=\"margin:0\">\
                <img src=\"http://127.0.0.1:9/nope.png\" alt=\"Remote\">\
                </body></html>";
    let data_url = format!(
        "data:text/html;base64,{}",
        megi_net::base64_encode(page.as_bytes())
    );
    let mut render_options = options();
    render_options.no_network = true;

    let output = render_url(&data_url, &render_options).expect("offline render");
    assert_eq!(output.stats.images_loaded, 0);
    assert_eq!(output.stats.images_failed, 1);
    assert!(
        output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("--no-network")),
        "{:?}",
        output.stats.warnings
    );
    let placeholder = count_color(&output.pixmap, megi_paint::IMAGE_PLACEHOLDER);
    assert!(
        placeholder < 100,
        "a skipped network image is broken, not a placeholder, got {placeholder} px"
    );
    assert!(count_ink(&output.pixmap) > 20, "the alt text must paint");
}

#[test]
fn test_max_images_cap_limits_fetches() {
    let page = "<!doctype html><html><body style=\"margin:0\">\
                <img src=\"/img.png\" style=\"width:10px;height:10px\">\
                <img src=\"/img.png\" style=\"width:10px;height:10px\">\
                <img src=\"/img.png\" style=\"width:10px;height:10px\">\
                </body></html>";
    let mut routes = HashMap::new();
    routes.insert(
        "/page.html".to_string(),
        Response::ok("text/html", page.as_bytes().to_vec()),
    );
    routes.insert(
        "/img.png".to_string(),
        Response::ok("image/png", fixture_bytes("assets/px.png")),
    );
    // Page + exactly one image fetch: the cap stops before the other two.
    let server = TestServer::spawn(routes, 2);

    let mut render_options = options();
    render_options.max_images = 1;
    let output = render_url(&server.url("/page.html"), &render_options).expect("render");
    assert_eq!(output.stats.images_loaded, 1);
    assert!(
        output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("loading only the 1 ")),
        "{:?}",
        output.stats.warnings
    );
}

#[test]
fn remote_documents_cannot_load_file_images() {
    // A data:/http(s) document joining an absolute file: URL must be blocked by the
    // loader policy, not read from disk.
    let path = fixture_dir().join("assets/px.png");
    let document = format!(
        "data:text/html,<html><body><img src='{}'></body></html>",
        file_url(&path)
    );
    let output = render_url(&document, &options()).expect("data document renders");
    assert_eq!(output.stats.images_loaded, 0, "file image must not load");
    assert!(output.stats.images_failed >= 1);
    assert!(
        output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("local file access is blocked")),
        "{:?}",
        output.stats.warnings
    );
}

#[test]
fn test_max_total_decoded_pixels_cap() {
    let page = "<!doctype html><html><body style=\"margin:0\">\
                <img src=\"/img.png\" style=\"width:10px;height:10px\">\
                </body></html>";
    let mut routes = HashMap::new();
    routes.insert(
        "/page.html".to_string(),
        Response::ok("text/html", page.as_bytes().to_vec()),
    );
    routes.insert(
        "/img.png".to_string(),
        Response::ok("image/png", fixture_bytes("assets/px.png")),
    );
    let server = TestServer::spawn(routes, 2);

    let mut render_options = options();
    render_options.max_total_decoded_pixels = 0;
    let output =
        render_url(&server.url("/page.html"), &render_options).expect("render with 0 pixel budget");
    assert_eq!(output.stats.images_loaded, 0);
    assert!(output.stats.images_failed >= 1);
    assert!(
        output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("pixel budget")),
        "warnings={:?}",
        output.stats.warnings
    );
}

#[test]
fn cap_discarded_images_are_reported_as_telemetry() {
    // #2250: images dropped by the `max_images` cap are only visible in free-form warning
    // text. Expose the count as structured telemetry so `--json` consumers can detect
    // silent content loss without parsing warnings.
    let page = "<!doctype html><html><body style=\"margin:0\">\
                <img src=\"/img.png\" style=\"width:10px;height:10px\">\
                <img src=\"/img.png\" style=\"width:10px;height:10px\">\
                <img src=\"/img.png\" style=\"width:10px;height:10px\">\
                </body></html>";
    let mut routes = HashMap::new();
    routes.insert(
        "/page.html".to_string(),
        Response::ok("text/html", page.as_bytes().to_vec()),
    );
    routes.insert(
        "/img.png".to_string(),
        Response::ok("image/png", fixture_bytes("assets/px.png")),
    );
    let server = TestServer::spawn(routes, 2);

    let mut render_options = options();
    render_options.max_images = 1;
    let output = render_url(&server.url("/page.html"), &render_options).expect("render");
    assert_eq!(output.stats.images_loaded, 1);
    // Three distinct <img> referenced, only one loaded: two discarded by the cap.
    assert_eq!(
        output.stats.images_capped, 2,
        "structured telemetry must report images dropped by the cap (warnings {:?})",
        output.stats.warnings
    );
}

#[test]
fn image_byte_budget_counts_every_skipped_image() {
    // #1666: when the total byte budget is exhausted, every subsequent image must be counted
    // as failed (telemetry), not silently abandoned by a `break`.
    let fixture = fixture_dir().join("images.html");
    let mut opts = options();
    // 1 byte total: the first real image exceeds it and each later one is skipped too.
    opts.max_total_image_bytes = 1;
    let output = render_url(&file_url(&fixture), &opts).expect("render with tight budget");
    assert!(
        output.stats.images_failed >= 2,
        "all skipped images must be counted as failed, got {} (warnings {:?})",
        output.stats.images_failed,
        output.stats.warnings
    );
}

#[test]
fn avif_image_is_loaded_and_painted() {
    // #1895: a real AVIF `<img>` must decode and paint instead of being discarded as
    // `ImageFormat::Unknown` (the old behavior on ecosia.org).
    let avif = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/image/tests/fixtures/lossless-sub8x8-palette.avif"),
    )
    .expect("avif fixture");
    let page = "<!doctype html><html><body style=\"margin:0\">\
                <img src=\"/photo.avif\" style=\"width:80px;height:80px\"></body></html>";
    let mut routes = HashMap::new();
    routes.insert(
        "/page.html".to_string(),
        Response::ok("text/html", page.as_bytes().to_vec()),
    );
    routes.insert("/photo.avif".to_string(), Response::ok("image/avif", avif));
    let server = TestServer::spawn(routes, 2);

    let output = render_url(&server.url("/page.html"), &options()).expect("avif render");
    assert_eq!(output.stats.images_loaded, 1, "AVIF must count as loaded");
    assert_eq!(output.stats.images_failed, 0, "AVIF must not be skipped");
    assert!(output.stats.image_bytes > 0, "AVIF bytes must be accounted");
    let white = count_color(&output.pixmap, megi_css::Color::new(255, 255, 255, 255));
    assert!(
        white < 800 * 600,
        "the AVIF must change pixels (white count {white})"
    );
}
