//! End-to-end tests for inline `<svg>` support (WP-5.11).
//!
//! The render pipeline serializes top-level inline SVGs after scripts and replaces them with
//! synthetic `<img src="data:image/svg+xml;base64,…">` elements before styles/layout, so the
//! regular SVG image path (intrinsic size, caps, warnings) applies. Offline only.

use std::path::{Path, PathBuf};

use megi_render::{RenderOptions, Viewport, render_url};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/render")
}

fn fixture_path(name: &str) -> String {
    format!("file://{}", fixture_dir().join(name).display())
}

fn options() -> RenderOptions {
    RenderOptions {
        viewport: Viewport::new(800, 600).expect("viewport"),
        ..RenderOptions::default()
    }
}

fn render_fixture(name: &str) -> megi_render::RenderOutput {
    render_url(&fixture_path(name), &options())
        .unwrap_or_else(|error| panic!("render {name}: {error}"))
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
const GREEN: megi_css::Color = megi_css::Color::new(0x00, 0xFF, 0x00, 0xFF);
const MAGENTA: megi_css::Color = megi_css::Color::new(0xFF, 0x00, 0xFF, 0xFF);
const YELLOW: megi_css::Color = megi_css::Color::new(0xFF, 0xCC, 0x00, 0xFF);
const ORANGE: megi_css::Color = megi_css::Color::new(0xFF, 0x88, 0x00, 0xFF);
const PURPLE: megi_css::Color = megi_css::Color::new(0x88, 0x00, 0xFF, 0xFF);

#[test]
fn inline_svg_is_rasterized_like_an_image() {
    let output = render_fixture("svg_inline_simple.html");
    assert_eq!(output.stats.inline_svgs, 1);
    assert_eq!(output.stats.svgs_rendered, 1);
    assert_eq!(output.stats.images_loaded, 1);
    assert_eq!(output.stats.images_failed, 0);
    assert!(
        count_color(&output.pixmap, RED) > 800,
        "inline SVG circle must paint, got {} px",
        count_color(&output.pixmap, RED)
    );
}

#[test]
fn inline_svg_fill_currentcolor_inherits_parent_color() {
    // MDN/Google ship icons with `fill="currentColor"`; the computed `color` of the host
    // element must reach the rasterized SVG instead of painting a black square.
    let output = render_fixture("svg_inline_current_color.html");
    assert_eq!(output.stats.inline_svgs, 1);
    assert!(
        count_color(&output.pixmap, BLUE) > 200,
        "currentColor must inherit the parent's computed blue, got {} blue px",
        count_color(&output.pixmap, BLUE)
    );
}

#[test]
fn inline_svg_stroke_currentcolor_inherits_class_color() {
    let output = render_fixture("svg_inline_current_color_class.html");
    assert_eq!(output.stats.inline_svgs, 1);
    let forest_green = megi_css::Color::new(0x00, 0x80, 0x00, 0xFF);
    assert!(
        count_color(&output.pixmap, forest_green) > 100,
        "stroke=currentColor must inherit the CSS class color, got {} px",
        count_color(&output.pixmap, forest_green)
    );
}

#[test]
fn inline_svg_currentcolor_inherits_through_nested_hosts() {
    let output = render_fixture("svg_inline_current_color_nested.html");
    assert_eq!(output.stats.inline_svgs, 1);
    assert!(
        count_color(&output.pixmap, BLUE) > 200,
        "color must inherit through nested hosts, got {} blue px",
        count_color(&output.pixmap, BLUE)
    );
}

#[test]
fn inline_svg_explicit_color_outranks_inherited_color() {
    let output = render_fixture("svg_inline_current_color_own.html");
    assert_eq!(output.stats.inline_svgs, 1);
    assert!(
        count_color(&output.pixmap, RED) > 200,
        "explicit SVG color must win, got {} red px",
        count_color(&output.pixmap, RED)
    );
    assert_eq!(
        count_color(&output.pixmap, BLUE),
        0,
        "parent color must not leak over an explicit SVG color"
    );
}

#[test]
fn inline_svg_mdn_style_icon_uses_inherited_stroke_color() {
    // Verbatim SVG markup from MDN's /en-US/docs/Web/CSS/color search icon (fill="none",
    // stroke="currentColor"), hosted on an element whose color comes from a CSS class.
    let output = render_fixture("svg_inline_mdn_icon.html");
    assert_eq!(output.stats.inline_svgs, 1);
    let mdn_blue = megi_css::Color::new(0x0B, 0x5F, 0xFF, 0xFF);
    assert!(
        count_color(&output.pixmap, mdn_blue) > 20,
        "MDN-style currentColor stroke must inherit the host color, got {} px",
        count_color(&output.pixmap, mdn_blue)
    );
}

#[test]
fn inline_svg_currentcolor_inherits_external_css_var() {
    // CSS Color 4 §5: currentColor is the element's computed `color`. CSS Variables 1 §3:
    // `var()` is substituted at computed-value time, so an external stylesheet defining
    // --icon-color and setting `color: var(--icon-color)` must color the rasterized icon.
    let output = render_fixture("svg_inline_external_color.html");
    assert_eq!(output.stats.inline_svgs, 1);
    assert!(
        count_color(&output.pixmap, ORANGE) > 200,
        "external CSS var(--icon-color) must reach currentColor, got {} orange px",
        count_color(&output.pixmap, ORANGE)
    );
}

#[test]
fn inline_svg_viewbox_honours_css_size() {
    let output = render_fixture("svg_inline_viewbox.html");
    assert_eq!(output.stats.inline_svgs, 1);
    assert!(
        count_color(&output.pixmap, BLUE) > 1_200,
        "40x40 CSS-sized inline viewBox must paint, got {} px",
        count_color(&output.pixmap, BLUE)
    );
}

#[test]
fn inline_svg_inside_inline_block_container() {
    let output = render_fixture("svg_inline_block.html");
    assert_eq!(output.stats.inline_svgs, 1);
    let green = count_color(&output.pixmap, GREEN);
    // The SVG keeps its 32x32 CSS size inside an inline-block container (not stretched).
    assert!(green > 700, "inline-block SVG must paint, got {green} px");
    assert!(
        green < 2_000,
        "inline-block SVG must keep its 32x32 size, got {green} px"
    );
}

#[test]
fn inline_svg_css_class_applies_to_the_synthetic_img() {
    let output = render_fixture("svg_inline_class.html");
    assert_eq!(output.stats.inline_svgs, 1);
    // `.icon { width:48px; height:24px }` is copied to the <img class="icon">, so the
    // 48x24 SVG must fill that CSS box (solid yellow rectangle).
    assert!(
        count_color(&output.pixmap, YELLOW) > 800,
        "class-styled inline SVG must paint, got {} px",
        count_color(&output.pixmap, YELLOW)
    );
}

#[test]
fn corrupt_inline_svg_warns_and_the_page_still_renders() {
    let output = render_fixture("svg_inline_corrupt.html");
    assert_eq!(output.stats.inline_svgs, 1, "node was replaced");
    assert_eq!(output.stats.images_failed, 1);
    assert!(
        output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("SVG render failed")),
        "corrupt inline SVG must warn: {:?}",
        output.stats.warnings
    );
    assert!(count_color(&output.pixmap, MAGENTA) > 500);
    assert!(!output.png.is_empty());
}

#[test]
fn multiple_inline_svgs_are_all_rendered() {
    let output = render_fixture("svg_inline_multiple.html");
    assert_eq!(output.stats.inline_svgs, 3);
    assert_eq!(output.stats.svgs_rendered, 3);
    for (label, color) in [("red", RED), ("blue", BLUE), ("green", GREEN)] {
        assert!(
            count_color(&output.pixmap, color) > 300,
            "{label} inline SVG must paint, got {} px",
            count_color(&output.pixmap, color)
        );
    }
}

#[test]
fn inline_svg_internal_use_is_supported() {
    let output = render_fixture("svg_inline_use.html");
    assert_eq!(output.stats.inline_svgs, 1);
    assert!(
        count_color(&output.pixmap, ORANGE) > 150,
        "href <use> tile must paint, got {} px",
        count_color(&output.pixmap, ORANGE)
    );
    assert!(
        count_color(&output.pixmap, PURPLE) > 30,
        "xlink:href <use> tile must paint, got {} px",
        count_color(&output.pixmap, PURPLE)
    );
}

#[test]
fn inline_svg_rendering_is_deterministic() {
    let first = render_fixture("svg_inline_multiple.html");
    let second = render_fixture("svg_inline_multiple.html");
    assert_eq!(first.png, second.png, "two renders must be byte-identical");
    assert_eq!(first.stats.inline_svgs, second.stats.inline_svgs);
}

#[test]
fn inline_svg_does_not_touch_the_network() {
    let offline = RenderOptions {
        no_network: true,
        ..options()
    };
    let output = render_url(&fixture_path("svg_inline_simple.html"), &offline)
        .expect("offline inline SVG render");
    assert_eq!(output.stats.inline_svgs, 1);
    assert_eq!(output.stats.svgs_rendered, 1);
    assert!(
        !output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("--no-network")),
        "data URLs must not count as network: {:?}",
        output.stats.warnings
    );
    assert!(count_color(&output.pixmap, RED) > 800);
}

#[test]
fn inline_svg_limits_are_non_fatal_warnings() {
    // One oversized inline SVG first (>1 MiB serialized) + 300 tiny ones (count cap 256).
    let mut page = String::from(
        "<!doctype html><html><head><style>html,body{margin:0}\
                                 .ok{width:32px;height:32px;background:#ff00ff}</style></head><body>",
    );
    let pad = "p".repeat(4096);
    page.push_str(
        "<svg width=\"10\" height=\"10\"><rect width=\"10\" height=\"10\" fill=\"#ff0000\"/>",
    );
    for _ in 0..300 {
        page.push_str("<rect x=\"0\" y=\"0\" width=\"1\" height=\"1\" data-pad=\"");
        page.push_str(&pad);
        page.push_str("\"/>");
    }
    page.push_str("</svg>");
    for _ in 0..300 {
        page.push_str(
            "<svg width=\"4\" height=\"4\" viewBox=\"0 0 4 4\"><rect width=\"4\" height=\"4\" fill=\"#0000ff\"/></svg>",
        );
    }
    page.push_str("<div class=\"ok\"></div></body></html>");
    let path = std::env::temp_dir().join(format!(
        "megi-render-inline-svg-limits-{}.html",
        std::process::id()
    ));
    std::fs::write(&path, page).expect("write temp page");
    let output = render_url(&fixture_path_from_path(&path), &options()).expect("limits render");
    let _ = std::fs::remove_file(&path);
    // #2250: inline SVGs have their own budget, so the default `max_inline_svgs` (256) caps
    // replacement and not `DEFAULT_MAX_IMAGES` (64) as the old shared-budget coupling did.
    assert_eq!(
        output.stats.inline_svgs, 256,
        "the default inline-SVG cap is 256, independent of the image budget"
    );
    // #2250: the discarded inline SVGs are exposed as structured telemetry, not only in
    // the free-form cap warning. 301 candidates with a 256 cap → at least 45 discarded.
    assert!(
        output.stats.inline_svgs_capped >= 45,
        "capped inline SVGs must be reported, got {}",
        output.stats.inline_svgs_capped
    );
    assert!(
        output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("more than 256")),
        "cap warning: {:?}",
        output.stats.warnings
    );
    assert!(
        output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("serialized markup")),
        "per-SVG size warning: {:?}",
        output.stats.warnings
    );
    assert!(count_color(&output.pixmap, MAGENTA) > 500);
}

fn fixture_path_from_path(path: &Path) -> String {
    format!("file://{}", path.display())
}

#[test]
fn inline_svg_breadth_bomb_is_skipped_before_serialization() {
    // A shallow but very wide <svg>: the 1 MiB byte cap is only checked after serializing,
    // so a node-count cap must reject it first (issue #466).
    let mut page = String::from(
        "<!doctype html><html><head><style>html,body{margin:0}         .ok{width:32px;height:32px;background:#ff00ff}</style></head><body>",
    );
    page.push_str("<svg width=\"10\" height=\"10\">");
    for _ in 0..5000 {
        page.push_str("<circle cx=\"1\" cy=\"1\" r=\"1\" fill=\"#ff0000\"/>");
    }
    page.push_str("</svg><div class=\"ok\"></div></body></html>");
    let path = std::env::temp_dir().join(format!(
        "megi-render-inline-svg-breadth-{}.html",
        std::process::id()
    ));
    std::fs::write(&path, page).expect("write temp page");
    let output = render_url(&fixture_path_from_path(&path), &options()).expect("breadth render");
    let _ = std::fs::remove_file(&path);
    assert_eq!(
        output.stats.inline_svgs, 0,
        "the breadth bomb must not be replaced"
    );
    assert!(
        output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("exceeds 4096 nodes")),
        "node-count warning: {:?}",
        output.stats.warnings
    );
    assert!(count_color(&output.pixmap, MAGENTA) > 500);
}

/// #2250: inline-SVG replacement has its own budget (`RenderOptions::max_inline_svgs`). The
/// loader's `max_images` budget no longer limits it: replacing only as many inline SVGs as
/// real page images could load was always a proxy, and it silently starved real `<img>` nodes.
#[test]
fn inline_svg_replacements_use_their_own_budget() {
    let mut body = String::new();
    for index in 0..6 {
        body.push_str(&format!(
            "<svg width=\"8\" height=\"8\"><rect width=\"8\" height=\"8\" fill=\"#{index}0{index}0{index}0\"/></svg>"
        ));
    }
    let source = format!("<!doctype html><html><body>{body}</body></html>");
    let url = format!(
        "data:text/html;base64,{}",
        data_url_base64(source.as_bytes())
    );

    // The image budget must not restrict inline-SVG replacement any more.
    let mut image_limited = options();
    image_limited.max_images = 2;
    let output = megi_render::render_url(&url, &image_limited).expect("render");
    assert_eq!(
        output.stats.inline_svgs, 6,
        "the image budget must not limit inline-SVG replacement"
    );
    assert_eq!(
        output.stats.inline_svgs_capped, 0,
        "nothing was over the inline-SVG cap: {:?}",
        output.stats.warnings
    );

    // The dedicated inline-SVG budget is what caps replacement, and its warning says so.
    let mut inline_limited = options();
    inline_limited.max_inline_svgs = 2;
    let output = megi_render::render_url(&url, &inline_limited).expect("render");
    assert_eq!(output.stats.inline_svgs, 2);
    assert_eq!(output.stats.inline_svgs_capped, 4);
    assert!(
        output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("more than 2 inline <svg>")),
        "the cap warning must name the inline-SVG limit: {:?}",
        output.stats.warnings
    );
    assert!(
        !output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("can be loaded")),
        "the old image-budget warning must be gone: {:?}",
        output.stats.warnings
    );

    // With the default budget all six fit.
    let output = megi_render::render_url(&url, &options()).expect("render");
    assert_eq!(output.stats.inline_svgs, 6);
}

/// Minimal base64 for the data URL above (tests only; no external dependency).
fn data_url_base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let value = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(ALPHABET[(value >> 18) as usize & 63] as char);
        out.push(ALPHABET[(value >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(value >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[value as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// The viewport cap bounds the canvas allocation, not just each side (#671).
#[test]
fn viewport_area_is_bounded() {
    // 8192x8192 is 256 MiB of RGBA; the area cap must reject it.
    assert!(Viewport::new(8192, 8192).is_err());
    // Each side still validates on its own.
    assert!(Viewport::new(8193, 100).is_err());
    assert!(Viewport::new(0, 100).is_err());
    // Real displays stay inside the area budget: 4096x4096 is exactly the cap.
    assert!(Viewport::new(4096, 4096).is_ok());
    assert!(Viewport::new(2560, 1440).is_ok());
    assert!(Viewport::new(5120, 2880).is_ok());
}

#[test]
fn large_inline_svg_data_url_is_not_truncated() {
    // sqlite.org replaces each pikchr diagram with a synthetic
    // `<img src="data:image/svg+xml;base64,…">` whose URL is ~65 KiB. The 64 KiB
    // per-attribute cap used to cut the base64 payload mid-stream, so the SVG parser saw
    // malformed XML and the image was skipped. Keep the payload well above that boundary.
    let pad = "p".repeat(60 * 1024);
    let page = format!(
        "<!doctype html><html><head><style>html,body{{margin:0;padding:0;background:#fff}}</style></head>\
         <body><svg width=\"60\" height=\"20\"><rect width=\"60\" height=\"20\" fill=\"#ff0000\" \
         data-pad=\"{pad}\"/></svg></body></html>"
    );
    let path = std::env::temp_dir().join(format!(
        "megi-render-inline-svg-large-url-{}.html",
        std::process::id()
    ));
    std::fs::write(&path, page).expect("write temp page");
    let output = render_url(&fixture_path_from_path(&path), &options()).expect("large SVG render");
    let _ = std::fs::remove_file(&path);
    assert_eq!(output.stats.inline_svgs, 1);
    assert_eq!(output.stats.images_loaded, 1);
    assert_eq!(
        output.stats.images_failed, 0,
        "the synthetic data: URL must decode whole: {:?}",
        output.stats.warnings
    );
    assert!(
        count_color(&output.pixmap, RED) > 800,
        "a >64 KiB inline SVG must still paint, got {} red px",
        count_color(&output.pixmap, RED)
    );
}
