//! The shell asks for the first viewport before the full-page scroll surface.

use megi_net::base64_encode;
use megi_webview::{WebView, WebViewOptions};

fn long_page() -> String {
    let html = "<body style='margin:0'><div style='height:4000px'>long</div></body>";
    format!("data:text/html;base64,{}", base64_encode(html.as_bytes()))
}

#[test]
fn the_first_viewport_reports_the_full_content_height() {
    let mut view = WebView::new(WebViewOptions::new(320, 200).expect("viewport")).expect("view");
    let page = long_page();
    let frame = view.load_viewport(&page).expect("viewport load");
    assert_eq!(frame.pixmap.height, 200, "only the viewport is rasterized");
    assert!(
        frame.content_height >= 4_000,
        "the full document height is still known: {}",
        frame.content_height
    );

    let frame = view.render_full_page().expect("full page");
    assert!(
        frame.pixmap.height >= 4_000,
        "the full-page raster is taller: {}",
        frame.pixmap.height
    );
}

/// Live timing probe. Run with:
/// `cargo test --release -p megi-webview --test viewport_first_tests -- --ignored --nocapture`
#[test]
#[ignore = "live network; run manually for the real-site audit"]
fn live_wikipedia_first_viewport() {
    let started = std::time::Instant::now();
    let mut view = WebView::new(WebViewOptions::new(1264, 675).expect("viewport")).expect("view");
    let frame = view
        .load_viewport("https://es.wikipedia.org/wiki/Edad_Media")
        .expect("wikipedia");
    eprintln!(
        "wikipedia viewport: {} ms, content {}x{}, pixmap {}x{}",
        started.elapsed().as_millis(),
        frame.content_width,
        frame.content_height,
        frame.pixmap.width,
        frame.pixmap.height
    );
    assert!(frame.content_height > 675);
    let full_started = std::time::Instant::now();
    let full = view.render_full_page().expect("full wikipedia");
    eprintln!(
        "wikipedia full page: {} ms, pixmap {}x{}",
        full_started.elapsed().as_millis(),
        full.pixmap.width,
        full.pixmap.height
    );
}
