//! The `max_images` budget must keep what the reader can see (WP-5.7, #2250).
//!
//! WHATWG HTML §4.8.4.3.6 defines the distance from the viewport a browser uses to decide
//! which images to fetch around the reader; CSS 2.2 §9.9 gives the geometry that distance is
//! measured on. This test pins the observable consequence: a page whose first `<img>`
//! elements are far below the viewport and whose last one is on screen keeps the on-screen
//! one when the budget only pays for a single image, and dropping it is not an option.

use std::path::{Path, PathBuf};

use megi_render::{RenderOptions, Viewport, render_url};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/render")
}

fn fixture_url(name: &str) -> String {
    format!("file://{}", fixture_dir().join(name).display())
}

fn options(max_images: usize) -> RenderOptions {
    RenderOptions {
        viewport: Viewport::new(800, 600).expect("viewport"),
        max_images,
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

#[test]
fn max_images_budget_keeps_the_viewport_image_over_document_order() {
    // Three references, two of them 1400px below the 800x600 viewport, one on screen.
    let output = render_url(&fixture_url("image_priority.html"), &options(1)).expect("render");

    assert_eq!(
        output.stats.images_loaded, 1,
        "the budget pays for exactly one image (warnings {:?})",
        output.stats.warnings
    );
    assert_eq!(
        output.stats.images_capped, 2,
        "both offscreen references must be reported as capped (warnings {:?})",
        output.stats.warnings
    );
    assert!(
        count_color(&output.pixmap, megi_css::Color::BLUE) > 0,
        "the in-viewport image must be the one kept by the budget"
    );
    assert_eq!(
        count_color(&output.pixmap, megi_css::Color::RED),
        0,
        "the offscreen images must be the ones dropped"
    );
    assert_eq!(
        count_color(&output.pixmap, megi_paint::IMAGE_PLACEHOLDER),
        0,
        "no visible placeholder may remain inside the viewport"
    );
    assert!(
        output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("nearest to the viewport")),
        "the warning must name the selection rule: {:?}",
        output.stats.warnings
    );
}

#[test]
fn the_same_document_and_viewport_always_load_the_same_images() {
    let url = fixture_url("image_priority.html");
    let first = render_url(&url, &options(2)).expect("first render");
    let second = render_url(&url, &options(2)).expect("second render");

    assert_eq!(first.stats.images_loaded, second.stats.images_loaded);
    assert_eq!(first.stats.images_capped, second.stats.images_capped);
    assert_eq!(
        first.pixmap.pixels, second.pixmap.pixels,
        "ranking must be deterministic: same document and viewport, same raster"
    );
}

#[test]
fn a_page_that_fits_its_budget_loads_every_image_in_document_order() {
    // No cap pressure: both the ranking pass and any reordering are skipped, so the third
    // reference (offscreen) is loaded as well.
    let output = render_url(&fixture_url("image_priority.html"), &options(64)).expect("render");

    assert_eq!(output.stats.images_loaded, 3);
    assert_eq!(output.stats.images_capped, 0);
    assert!(count_color(&output.pixmap, megi_css::Color::BLUE) > 0);
    assert_eq!(
        count_color(&output.pixmap, megi_paint::IMAGE_PLACEHOLDER),
        0
    );
}
