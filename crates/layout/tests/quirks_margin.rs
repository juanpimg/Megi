//! Quirks-mode (`BackCompat`) top-margin collapsing.
//!
//! Chrome ignores the top margin that the first in-flow block of the body would
//! collapse out of the page when the document is parsed in quirks mode (no doctype,
//! HTML 3.2, or HTML 4.01 Transitional without a system identifier). Standards and
//! limited-quirks documents are shifted down by that margin. `68k_news` is the corpus
//! fixture that depends on the quirk (`<!DOCTYPE HTML PUBLIC "-//W3C//DTD HTML 3.2
//! Final//EN">`, `<center><h1>` with the UA `margin: 0.67em 0`).

use std::collections::HashMap;

use megi_core::{Document, Namespace, NodeId, QuirksMode};
use megi_css::{ComputedStyle, Display, Length, RectEdges};
use megi_layout::{LayoutBox, Rect, layout_document_with_replaced_sizes};

const H1_MARGIN: f32 = 21.44;

fn block_style() -> ComputedStyle {
    let mut style = ComputedStyle::initial();
    style.display = Display::Block;
    style.width = Length::Auto;
    style
}

/// `html > body > center > h1`, with the h1 carrying the UA top margin.
fn setup() -> (Document, HashMap<NodeId, ComputedStyle>, NodeId) {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    let center = doc.create_element(Namespace::Html, "center", vec![]);
    let h1 = doc.create_element(Namespace::Html, "h1", vec![]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    doc.append_child(body, center);
    doc.append_child(center, h1);

    let mut styles = HashMap::new();
    styles.insert(html, block_style());
    styles.insert(body, block_style());
    styles.insert(center, block_style());
    let mut h1_style = block_style();
    let mut margin = RectEdges::all(Length::Px(0.0));
    margin.top = Length::Px(H1_MARGIN);
    h1_style.margin = margin;
    styles.insert(h1, h1_style);
    (doc, styles, h1)
}

fn layout(doc: &Document, styles: &HashMap<NodeId, ComputedStyle>) -> LayoutBox {
    layout_document_with_replaced_sizes(
        doc,
        styles,
        Rect::new(0.0, 0.0, 1024.0, 768.0),
        &HashMap::new(),
    )
    .expect("layout")
}

fn find_box(root: &LayoutBox, id: NodeId) -> Option<&LayoutBox> {
    if root.node_id() == Some(id) {
        return Some(root);
    }
    root.children.iter().find_map(|child| find_box(child, id))
}

fn h1_top(mode: QuirksMode) -> f32 {
    let (mut doc, styles, h1) = setup();
    doc.quirks_mode = mode;
    let tree = layout(&doc, &styles);
    find_box(&tree, h1).expect("h1 box").dimensions.content.y
}

#[test]
fn quirks_mode_drops_the_collapsed_out_top_margin() {
    assert_eq!(
        h1_top(QuirksMode::Quirks),
        0.0,
        "a BackCompat document paints the first block at the page top, like Chrome"
    );
}

#[test]
fn standards_and_limited_quirks_keep_the_margin() {
    for mode in [QuirksMode::NoQuirks, QuirksMode::LimitedQuirks] {
        assert_eq!(
            h1_top(mode),
            H1_MARGIN,
            "only BackCompat drops the margin ({mode:?})"
        );
    }
}
