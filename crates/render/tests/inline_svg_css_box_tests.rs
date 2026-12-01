//! An inline `<svg>` must keep the box the author's CSS gives it, not the box implied by
//! its intrinsic size (REAL-SITE-VISUAL-AUDIT defect 1).
//!
//! The pipeline replaces a top-level inline `<svg>` with a synthetic `<img src="data:…">`
//! before style resolution. Copied attributes alone are not enough: a type selector
//! (`svg { width: 1em }`) or a descendant selector (`.icon-row svg { … }`) matches the
//! `svg` *element*, so once the element is an `<img>` those rules stop applying and the
//! icon paints at its `viewBox` size (here 100×50 px, i.e. 320–640 px on mdBook).
//!
//! What the substitute inherits is CSS 2.2 §10.3 (width/height/margins of the box) and
//! §12.1 (`display`), so the assertions below are about painted geometry, not internals.
//! Offline only.

use std::path::{Path, PathBuf};

use megi_display::DisplayItem;
use megi_render::{RenderOptions, Viewport, render_url};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/render")
}

fn render_fixture(name: &str) -> megi_render::RenderOutput {
    let url = format!("file://{}", fixture_dir().join(name).display());
    let options = RenderOptions {
        viewport: Viewport::new(800, 600).expect("viewport"),
        ..RenderOptions::default()
    };
    render_url(&url, &options).unwrap_or_else(|error| panic!("render {name}: {error}"))
}

/// Painted rectangles of every replaced element, in display-list order.
fn image_rects(output: &megi_render::RenderOutput) -> Vec<megi_display::Rect> {
    output
        .display_list
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Image { rect, .. } => Some(*rect),
            _ => None,
        })
        .collect()
}

fn count_color(pixmap: &megi_paint::Pixmap, color: megi_css::Color) -> usize {
    pixmap
        .pixels
        .iter()
        .filter(|pixel| **pixel == color)
        .count()
}

const RED: megi_css::Color = megi_css::Color::new(0xFF, 0x00, 0x00, 0xFF);
const BLUE: megi_css::Color = megi_css::Color::new(0x00, 0x00, 0xFF, 0xFF);

/// `svg { width: 1em; height: 1em }` with the default 16 px font: a 16×16 box.
#[test]
fn inline_svg_keeps_the_box_from_a_type_selector() {
    let output = render_fixture("svg_inline_css_box.html");
    assert_eq!(output.stats.inline_svgs, 2, "both SVGs are replaced");

    let rects = image_rects(&output);
    assert_eq!(rects.len(), 2, "two replaced elements, got {rects:?}");
    let first = rects[0];
    assert_eq!(
        (first.x, first.y, first.width, first.height),
        (0.0, 0.0, 16.0, 16.0),
        "`svg {{ width: 1em; height: 1em }}` must size the icon box, got {first:?}"
    );

    // The painted ink follows the box: 16×16 = 256 px, not the 100×50 = 5000 px of the
    // viewBox-derived intrinsic size.
    let red = count_color(&output.pixmap, RED);
    assert!(
        (200..=260).contains(&red),
        "icon ink must cover its 16x16 CSS box, got {red} red px"
    );
}

/// `svg { … }` and `.icon-row svg { … }`: the descendant selector wins, and its
/// `margin-left` survives the replacement too (CSS 2.2 §10.3.3 horizontal margins).
#[test]
fn inline_svg_keeps_a_descendant_selector_box_and_margin() {
    let output = render_fixture("svg_inline_css_box.html");
    let rects = image_rects(&output);
    assert_eq!(rects.len(), 2, "two replaced elements, got {rects:?}");
    let second = rects[1];
    assert_eq!(
        (second.x, second.width, second.height),
        (8.0, 32.0, 32.0),
        "`.icon-row svg {{ width: 2em; height: 2em; margin-left: 8px }}` must apply, got {second:?}"
    );

    let blue = count_color(&output.pixmap, BLUE);
    assert!(
        (900..=1100).contains(&blue),
        "icon ink must cover its 32x32 CSS box, got {blue} blue px"
    );
}
