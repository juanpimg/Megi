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

/// Whether `rect` covers any pixel of the `width`x`height` viewport at the origin.
fn intersects_viewport(rect: megi_display::Rect, width: f32, height: f32) -> bool {
    rect.x < width && rect.x + rect.width > 0.0 && rect.y < height && rect.y + rect.height > 0.0
}

/// Counts, in the display list, the images drawn and the placeholders drawn inside the
/// viewport, plus every placeholder the list still carries (paint culls to the viewport).
fn drawn(output: &megi_render::RenderOutput, width: f32, height: f32) -> (usize, usize, usize) {
    let (mut images, mut visible_placeholders, mut placeholders) = (0, 0, 0);
    for item in &output.display_list.items {
        match item {
            megi_display::DisplayItem::Image { rect, .. }
                if intersects_viewport(*rect, width, height) =>
            {
                images += 1;
            }
            megi_display::DisplayItem::SolidColor { rect, color }
                if *color == megi_paint::IMAGE_PLACEHOLDER =>
            {
                placeholders += 1;
                if intersects_viewport(*rect, width, height) {
                    visible_placeholders += 1;
                }
            }
            _ => {}
        }
    }
    (images, visible_placeholders, placeholders)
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
    let (visible_images, visible_placeholders, placeholders) = drawn(&output, 800.0, 600.0);
    assert_eq!(
        visible_images, 1,
        "the display list must draw the visible image"
    );
    assert_eq!(
        visible_placeholders, 0,
        "the display list must not paint a placeholder inside the viewport"
    );
    assert_eq!(
        placeholders, 0,
        "paint culls everything outside the viewport, so a dropped offscreen image is \
         invisible by construction; `images_capped` is where the drop is reported"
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

#[test]
fn a_64_reference_cap_keeps_every_visible_image() {
    // Six offscreen references precede the 64 visible ones. With a 64-reference budget,
    // document order would spend six slots on the offscreen images and leave six visible
    // placeholders; the viewport ranking must spend all 64 on the visible grid.
    let first = render_url(&fixture_url("image_priority_64.html"), &options(64)).expect("render");
    assert_eq!(
        first.stats.images_loaded, 64,
        "the budget pays for 64 images (warnings {:?})",
        first.stats.warnings
    );
    assert_eq!(
        first.stats.images_capped, 6,
        "the six offscreen references are the ones dropped (warnings {:?})",
        first.stats.warnings
    );
    assert!(
        count_color(&first.pixmap, megi_css::Color::BLUE) > 100_000,
        "all 64 visible 40x40 images must paint, got {} blue px",
        count_color(&first.pixmap, megi_css::Color::BLUE)
    );
    assert_eq!(
        count_color(&first.pixmap, megi_css::Color::RED),
        0,
        "no offscreen red image may consume a budget slot"
    );
    assert_eq!(
        count_color(&first.pixmap, megi_paint::IMAGE_PLACEHOLDER),
        0,
        "no visible placeholder may remain inside the viewport"
    );
    let (visible_images, visible_placeholders, _) = drawn(&first, 800.0, 600.0);
    assert_eq!(visible_images, 64);
    assert_eq!(visible_placeholders, 0);

    let second = render_url(&fixture_url("image_priority_64.html"), &options(64)).expect("render");
    assert_eq!(first.stats.images_loaded, second.stats.images_loaded);
    assert_eq!(first.stats.images_capped, second.stats.images_capped);
    assert_eq!(
        first.pixmap.pixels, second.pixmap.pixels,
        "the 64-image selection must be deterministic"
    );
}

#[test]
fn inline_svg_cap_does_not_spend_the_real_image_budget() {
    // 300 inline SVGs + two real <img>: the inline-SVG pass keeps its own 256 cap, and
    // the synthetic replacements must neither trigger the image geometry pass nor count
    // as `images_capped` (the old shared bound made 258 references look like a real cap).
    let output = render_url(&fixture_url("many_inline_svgs.html"), &options(256)).expect("render");
    assert_eq!(output.stats.inline_svgs, 256);
    assert_eq!(output.stats.inline_svgs_capped, 44);
    assert_eq!(output.stats.images_loaded, 258, "256 synthetic + 2 real");
    assert_eq!(
        output.stats.images_capped, 0,
        "synthetic inline SVGs must not consume max_images: {:?}",
        output.stats.warnings
    );
    assert_eq!(output.stats.images_failed, 0);
    assert!(
        count_color(&output.pixmap, megi_css::Color::BLUE) > 0,
        "the two real page images must still paint"
    );
    assert!(
        !output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("page references")),
        "no real-image cap warning may be emitted: {:?}",
        output.stats.warnings
    );
    assert!(
        output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("more than 256 inline <svg>")),
        "the inline-SVG cap warning must still be reported: {:?}",
        output.stats.warnings
    );
}
