//! Inline `<svg><text>` must be rasterized with the page font database.
//!
//! SVG 1.1 §10.9: `font-family` is resolved against the fonts available to the
//! document. Inline SVG is turned into an image (`inline_svg.rs`) and drawn by the
//! SVG rasterizer, whose text used to fall back to the static bundled
//! `FontDatabase`, so `@font-face` and `--system-fonts` were ignored there and the
//! same glyphs were painted for a webfont page and its fallback twin (issue
//! #2314). These tests pin the observable consequence: the two pages must paint
//! different pixels.

use std::path::{Path, PathBuf};

use megi_render::{RenderOptions, RenderOutput, Viewport, render_url};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/render")
}

/// Temporary document directory with the Open Sans subset copied next to the
/// page, so the `@font-face` `url()` resolves offline through `file:`.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "megi-inline-svg-fonts-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    std::fs::copy(
        fixture_dir().join("OpenSans-Regular-latin.woff2"),
        dir.join("OpenSans-Regular-latin.woff2"),
    )
    .expect("copy webfont fixture");
    dir
}

const PAGE: &str = "<!DOCTYPE html><html><head><style>\
     html, body { margin: 0; padding: 0; background: #ffffff; }\
     </style></head><body>\
     <svg xmlns=\"http://www.w3.org/2000/svg\" width=\"360\" height=\"80\">\
       <text x=\"8\" y=\"60\" font-family=\"Open Sans Web\" font-size=\"48\" \
             fill=\"#000000\">WWWWWWWW</text>\
     </svg></body></html>";

const FONT_FACE: &str = "@font-face { font-family: \"Open Sans Web\"; \
     src: url(\"OpenSans-Regular-latin.woff2\") format(\"woff2\"); \
     font-weight: 400; font-style: normal; }";

fn render_page(dir: &Path, html: &str) -> RenderOutput {
    let document = dir.join("index.html");
    std::fs::write(&document, html).expect("write page");
    let options = RenderOptions {
        viewport: Viewport::new(420, 160).expect("viewport"),
        ..RenderOptions::default()
    };
    render_url(&format!("file://{}", document.display()), &options).expect("render page")
}

fn with_font_face() -> String {
    PAGE.replace("<style>", &format!("<style>{FONT_FACE}"))
}

fn differing_pixels(a: &megi_raster::Pixmap, b: &megi_raster::Pixmap) -> usize {
    assert_eq!(a.width, b.width, "same viewport width");
    assert_eq!(a.height, b.height, "same viewport height");
    a.pixels
        .iter()
        .zip(&b.pixels)
        .filter(|(left, right)| left != right)
        .count()
}

fn ink(pixmap: &megi_raster::Pixmap) -> usize {
    pixmap
        .pixels
        .iter()
        .filter(|pixel| **pixel != megi_css::Color::new(0xFF, 0xFF, 0xFF, 0xFF))
        .count()
}

#[test]
fn inline_svg_text_uses_the_page_webfont() {
    let dir = temp_dir("webfont");
    let web = render_page(&dir, &with_font_face());
    let fallback = render_page(&dir, PAGE);
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        web.stats.fonts_loaded >= 1,
        "@font-face must load: stats={:?}",
        web.stats
    );
    assert_eq!(web.stats.fonts_failed, 0, "stats={:?}", web.stats);
    // The web page must paint the webfont's glyphs. The fallback page paints no
    // ink here because the bundled database has no face for the unknown
    // `Open Sans Web` family and the SVG rasterizer has no generic fallback;
    // only the *difference* is pinned, so a future fallback improvement is free.
    assert!(ink(&web.pixmap) > 200, "webfont SVG text must paint ink");

    // Open Sans subset versus the bundled-only page: different advances and
    // glyph outlines, so the rasterized inline SVG must differ.
    let differing = differing_pixels(&web.pixmap, &fallback.pixmap);
    assert!(
        differing > 100,
        "inline SVG text ignored the page webfont: only {differing} pixels differ"
    );
}

#[test]
fn inline_svg_text_without_webfont_is_deterministic() {
    let dir = temp_dir("deterministic");
    let first = render_page(&dir, PAGE);
    let second = render_page(&dir, PAGE);
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(
        differing_pixels(&first.pixmap, &second.pixmap),
        0,
        "bundled-font rendering must stay deterministic (#1665)"
    );
    assert_eq!(first.png, second.png, "PNG bytes must be reproducible");
}
