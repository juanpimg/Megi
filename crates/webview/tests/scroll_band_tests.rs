//! On-demand scroll bands match the full-page raster.

use megi_net::base64_encode;
use megi_webview::{WebView, WebViewOptions};

fn band_page() -> String {
    let html = "<body style='margin:0'>\
        <div style='height:400px;background:#ff0000'></div>\
        <div style='height:1200px;background:#00ff00'></div>\
        <div style='height:400px;background:#0000ff'></div>\
        <div style='height:2000px;background:linear-gradient(#ffffff,#000000)'></div>\
        </body>";
    format!("data:text/html;base64,{}", base64_encode(html.as_bytes()))
}

fn view() -> WebView {
    let mut view = WebView::new(WebViewOptions::new(160, 100).expect("viewport")).expect("view");
    let page = band_page();
    view.load_viewport(&page).expect("viewport load");
    view
}

fn assert_band_matches(full: &megi_raster::Pixmap, band: &megi_raster::Pixmap, top: u32) {
    let width = full.width as usize;
    let band_width = band.width as usize;
    assert_eq!(band_width, width);
    for row in 0..band.height as usize {
        let full_start = (top as usize + row) * width;
        let band_start = row * band_width;
        assert_eq!(
            &band.pixels[band_start..band_start + band_width],
            &full.pixels[full_start..full_start + width],
            "band row {row} (document row {}) differs from the full-page crop",
            top as usize + row
        );
    }
}

#[test]
fn a_band_matches_the_same_rows_of_the_full_page() {
    let mut view = view();
    let full = view.render_full_page().expect("full page");
    assert!(full.pixmap.height >= 4_000);
    let full_pixels = full.pixmap.clone();

    let band = view.render_region(1_400, 200).expect("band");
    assert_eq!(band.region_top, 1_400);
    assert_eq!(band.pixmap.width, 160);
    assert_eq!(band.pixmap.height, 200);
    assert_band_matches(&full_pixels, &band.pixmap, 1_400);

    let gradient = view.render_region(2_000, 200).expect("gradient band");
    assert_band_matches(&full_pixels, &gradient.pixmap, 2_000);
}

#[test]
fn a_region_past_the_document_is_clamped_to_one_row() {
    let mut view = view();
    let _full = view.render_full_page().expect("full page");
    let band = view.render_region(99_999, 200).expect("clamped band");
    assert!(
        band.region_top < 4_000,
        "top is clamped: {}",
        band.region_top
    );
    assert_eq!(band.pixmap.height, 1);
}
