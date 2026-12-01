//! Relative `url(...)` in an external stylesheet resolves against the stylesheet URL
//! (CSS Values 4 §4.3), not against the document URL.

use std::path::{Path, PathBuf};

use megi_render::{RenderOptions, Viewport, render_url};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/render/external_css_url")
        .join(name)
}

#[test]
fn background_url_resolves_against_the_stylesheet() {
    let document = fixture("index.html");
    let options = RenderOptions {
        viewport: Viewport::new(200, 100).expect("viewport"),
        ..RenderOptions::default()
    };
    let output = render_url(&format!("file://{}", document.display()), &options)
        .expect("render external CSS fixture");
    let red: megi_css::Color = megi_css::Color::new(0xFF, 0x00, 0x00, 0xFF);
    let painted = output
        .pixmap
        .pixels
        .iter()
        .filter(|pixel| **pixel == red)
        .count();
    assert!(
        painted > 500,
        "sub/tile.svg must load relative to sub/site.css, got {painted} red px; warnings={:?}",
        output.stats.warnings
    );
    assert!(
        !output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("skipping background image")),
        "no background must be skipped: {:?}",
        output.stats.warnings
    );
}
