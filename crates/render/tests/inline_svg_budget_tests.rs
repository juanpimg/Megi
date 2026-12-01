//! #2250: inline `<svg>` elements become synthetic `<img data:image/svg+xml;base64,…>`
//! replacement nodes before layout. Those nodes are an internal detail, not page images:
//! they must not consume the loader's `max_images` budget and silently starve real `<img>`
//! elements that appear after them, as happened on bbc.com and clarin.com.
//!
//! The replacement pass and the loader each have their own independent budget
//! (`RenderOptions::max_inline_svgs` and `RenderOptions::max_images`).

use std::path::{Path, PathBuf};

use megi_render::{RenderOptions, Viewport, render_url};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/render")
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

const RED: megi_css::Color = megi_css::Color::new(0xFF, 0x00, 0x00, 0xFF);
const GREEN: megi_css::Color = megi_css::Color::new(0x00, 0xFF, 0x00, 0xFF);
const BLUE: megi_css::Color = megi_css::Color::new(0x00, 0x00, 0xFF, 0xFF);
const MAGENTA: megi_css::Color = megi_css::Color::new(0xFF, 0x00, 0xFF, 0xFF);
const YELLOW: megi_css::Color = megi_css::Color::new(0xFF, 0xCC, 0x00, 0xFF);
const ORANGE: megi_css::Color = megi_css::Color::new(0xFF, 0x88, 0x00, 0xFF);

fn data_url(source: &[u8], mime: &str) -> String {
    format!("data:{mime};base64,{}", megi_net::base64_encode(source))
}

/// Six inline SVGs followed by two real `<img>` elements, with a budget of two real images.
/// Every inline SVG must be replaced and rasterized, and both real images must load: the
/// synthetic nodes never touch the image budget.
#[test]
fn inline_svg_replacements_do_not_consume_the_image_budget() {
    let png = std::fs::read(fixture_dir().join("assets/px.png")).expect("px.png fixture");
    let image = data_url(&png, "image/png");
    let mut body = String::new();
    for fill in [
        "#ff0000", "#00ff00", "#0000ff", "#ff00ff", "#ffcc00", "#ff8800",
    ] {
        body.push_str(&format!(
            "<svg width=\"24\" height=\"24\"><rect width=\"24\" height=\"24\" fill=\"{fill}\"/></svg>"
        ));
    }
    // The real images come after the inline SVGs: with a shared budget they were silently
    // dropped before ever being collected.
    for _ in 0..2 {
        body.push_str(&format!(
            "<img src=\"{image}\" style=\"width:10px;height:10px\">"
        ));
    }
    let source = format!("<!doctype html><html><body style=\"margin:0\">{body}</body></html>");
    let url = data_url(source.as_bytes(), "text/html");
    let mut limited = options();
    limited.max_images = 2;

    let output = render_url(&url, &limited).expect("render");
    assert_eq!(
        output.stats.inline_svgs, 6,
        "every inline SVG must be replaced regardless of the image budget"
    );
    assert_eq!(
        output.stats.svgs_rendered, 6,
        "every synthetic replacement must be rasterized"
    );
    assert_eq!(
        output.stats.images_loaded, 8,
        "6 synthetic inline-SVG images + 2 real <img> must load (warnings {:?})",
        output.stats.warnings
    );
    assert_eq!(
        output.stats.images_failed, 0,
        "nothing may fail: {:?}",
        output.stats.warnings
    );
    assert_eq!(
        output.stats.images_capped, 0,
        "real images fit the budget; only synthetic nodes were at stake"
    );
    for (label, color) in [
        ("red", RED),
        ("green", GREEN),
        ("blue", BLUE),
        ("magenta", MAGENTA),
        ("yellow", YELLOW),
        ("orange", ORANGE),
    ] {
        let painted = count_color(&output.pixmap, color);
        assert!(
            painted > 200,
            "{label} inline SVG must paint, got {painted} px"
        );
    }
}

/// Same defect expressed only through rasterization telemetry: six synthetic SVG images plus
/// two real data-URL images must all render when `max_images` is two.
#[test]
fn synthetic_svgs_do_not_starve_real_images() {
    let png = std::fs::read(fixture_dir().join("assets/px.png")).expect("px.png fixture");
    let image = data_url(&png, "image/png");
    let mut body = String::new();
    for index in 0..6 {
        body.push_str(&format!(
            "<svg width=\"8\" height=\"8\"><rect width=\"8\" height=\"8\" fill=\"#{index}0{index}0{index}0\"/></svg>"
        ));
    }
    for _ in 0..2 {
        body.push_str(&format!(
            "<img src=\"{image}\" style=\"width:10px;height:10px\">"
        ));
    }
    let source = format!("<!doctype html><html><body style=\"margin:0\">{body}</body></html>");
    let url = data_url(source.as_bytes(), "text/html");
    let mut limited = options();
    limited.max_images = 2;

    let output = render_url(&url, &limited).expect("render");
    assert_eq!(
        output.stats.svgs_rendered, 6,
        "every inline SVG must be rasterized (warnings {:?})",
        output.stats.warnings
    );
    assert_eq!(
        output.stats.images_loaded, 8,
        "6 synthetic inline-SVG images + 2 real <img> must load (warnings {:?})",
        output.stats.warnings
    );
    assert_eq!(
        output.stats.images_failed, 0,
        "nothing may fail: {:?}",
        output.stats.warnings
    );
    assert_eq!(
        output.stats.images_capped, 0,
        "no real <img> was dropped by the budget"
    );
}
