//! Declarative Shadow DOM end to end: `<slot>` distribution and `:host`
//! (WHATWG HTML §13.3, CSS Scoping Level 1 §3).
//!
//! `tests/fixtures/render/dsd_slot.html` is the minimal MDN shape: a custom element whose
//! declarative shadow root contains `:host { display: contents }`, one flex card and a
//! `<slot>` with fallback content, plus a single light-DOM `<span>LIGHT</span>`. Before slot
//! distribution the light DOM stayed next to the shadow card (duplicated) and the slot
//! painted its fallback; the assertions below are the observable difference.

use std::path::PathBuf;

use megi_core::NodeId;
use megi_css::Color;
use megi_display::DisplayItem;
use megi_layout::{BoxType, LayoutBox};
use megi_render::{RenderOptions, RenderOutput, Viewport, render_url};

fn workspace_file(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .join(relative)
}

fn render_fixture(name: &str) -> RenderOutput {
    let path = workspace_file(&format!("tests/fixtures/render/{name}"));
    let url = format!("file://{}", path.display().to_string().replace(' ', "%20"));
    render_url(
        &url,
        &RenderOptions {
            viewport: Viewport::new(400, 200).expect("viewport"),
            ..RenderOptions::default()
        },
    )
    .expect("render fixture")
}

fn data_url(html: &str) -> String {
    let encoded: String = html
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-_.~ ".contains(&byte) {
                if byte == b' ' {
                    "%20".to_string()
                } else {
                    (byte as char).to_string()
                }
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect();
    format!("data:text/html,{encoded}")
}

fn render_html(html: &str) -> RenderOutput {
    render_url(
        &data_url(html),
        &RenderOptions {
            viewport: Viewport::new(400, 200).expect("viewport"),
            ..RenderOptions::default()
        },
    )
    .expect("render data url")
}

fn element_with_class(document: &megi_core::Document, class: &str) -> NodeId {
    document
        .descendants(document.root())
        .find(|&node| {
            document.node(node).as_element().is_some_and(|el| {
                el.get_attribute("class")
                    .is_some_and(|value| value.split_ascii_whitespace().any(|c| c == class))
            })
        })
        .unwrap_or_else(|| panic!("no element with class `{class}`"))
}

fn element_named(document: &megi_core::Document, local_name: &str) -> NodeId {
    document
        .descendants(document.root())
        .find(|&node| {
            document
                .node(node)
                .as_element()
                .is_some_and(|el| el.local_name.eq_ignore_ascii_case(local_name))
        })
        .unwrap_or_else(|| panic!("no <{local_name}> element"))
}

fn box_of_node(root: &LayoutBox, node: NodeId) -> Option<&LayoutBox> {
    let matches = match root.box_type {
        BoxType::BlockNode(id)
        | BoxType::InlineNode(id)
        | BoxType::InlineBlock(id)
        | BoxType::Replaced(id) => id == node,
        _ => false,
    };
    if matches {
        return Some(root);
    }
    root.children
        .iter()
        .find_map(|child| box_of_node(child, node))
}

/// Rectangles of every painted text run whose text contains `needle`.
fn text_rects(output: &RenderOutput, needle: &str) -> Vec<(String, megi_core::Rect)> {
    output
        .display_list
        .items
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Text { text, rect, .. } if text.contains(needle) => {
                Some((text.clone(), *rect))
            }
            _ => None,
        })
        .collect()
}

/// WHATWG HTML §13.3.3: assigned nodes replace the slot's fallback content, and the light
/// DOM is not painted next to the shadow tree.
#[test]
fn slot_distributes_light_dom_into_the_shadow_tree() {
    let output = render_fixture("dsd_slot.html");
    let light = text_rects(&output, "LIGHT");
    assert_eq!(
        light.len(),
        1,
        "LIGHT must be painted exactly once, got {light:?} (warnings={:?})",
        output.stats.warnings
    );
    assert!(
        text_rects(&output, "fallback").is_empty(),
        "a filled <slot> must not paint its fallback content"
    );

    let card_node = element_with_class(&output.document, "card");
    let card = box_of_node(&output.layout, card_node).expect("the .card box is laid out");
    let card_rect = card.dimensions.border_box();
    let (_, light_rect) = &light[0];
    assert!(
        light_rect.x >= card_rect.x
            && light_rect.x + light_rect.width <= card_rect.x + card_rect.width + 0.5
            && light_rect.y >= card_rect.y
            && light_rect.y + light_rect.height <= card_rect.y + card_rect.height + 0.5,
        "LIGHT {light_rect:?} must be painted inside the .card box {card_rect:?}"
    );
}

/// CSS Scoping Level 1 §3: `:host` styles the shadow host. `display: contents` is the
/// declaration MDN relies on, and it removes the host's own box from layout.
#[test]
fn host_display_contents_removes_the_host_box() {
    let output = render_fixture("dsd_slot.html");
    let host = element_named(&output.document, "my-widget");
    assert!(
        box_of_node(&output.layout, host).is_none(),
        "`:host {{ display: contents }}` must drop the host box from layout"
    );
    assert!(
        box_of_node(&output.layout, element_with_class(&output.document, "card")).is_some(),
        "the distributed shadow content must still be laid out"
    );
}

/// WHATWG HTML §13.3.1: `shadowrootmode` is the standard attribute; markup that only sends
/// the standard form must expand too.
#[test]
fn standard_shadowrootmode_attribute_is_expanded() {
    let output = render_html(
        "<body><my-widget><template shadowrootmode=\"open\"><p>STANDARD-MODE</p></template></my-widget></body>",
    );
    assert!(
        !text_rects(&output, "STANDARD-MODE").is_empty(),
        "shadowrootmode=open content must be painted, warnings={:?}",
        output.stats.warnings
    );
}

/// `:host { color }` reaches the shadow tree through inheritance (CSS Scoping §3).
#[test]
fn host_color_inherits_into_the_shadow_tree() {
    let output = render_html(
        "<body><my-widget><template shadowroot=\"open\"><style>:host { color: rgb(255, 0, 0) }</style><p>HOST-STYLE</p></template></my-widget></body>",
    );
    let red = Color {
        r: 255,
        g: 0,
        b: 0,
        a: 255,
    };
    let colors: Vec<Color> = output
        .display_list
        .items
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Text { text, color, .. } if text.contains("HOST-STYLE") => Some(*color),
            _ => None,
        })
        .collect();
    assert_eq!(
        colors,
        vec![red],
        "`:host {{ color }}` must inherit into the shadow tree"
    );
}

/// Golden PNG of the whole fixture; regenerate with `cargo run --release -p megi-render --bin render`.
/// Regenerated when the bundled `sans-serif` became Liberation Sans (Chromium's
/// Linux Arial substitute), which changes the metrics of `font: 16px sans-serif`.
#[test]
fn fixture_png_is_byte_identical_to_golden() {
    let output = render_fixture("dsd_slot.html");
    let golden = include_bytes!("golden/dsd_slot.png");
    assert_eq!(
        output.png.len(),
        golden.len(),
        "dsd_slot PNG length changed; regenerate crates/render/tests/golden/dsd_slot.png"
    );
    assert!(output.png == golden, "dsd_slot PNG drifted from its golden");
}
