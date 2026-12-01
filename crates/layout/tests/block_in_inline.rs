//! CSS 2.2 §9.2.1.1: an inline box that contains a block-level child is broken up.
//!
//! The inline box and its inline content are split around the block, and the block
//! becomes a sibling inside an anonymous block box of the nearest block container.
//! Live symptom: www.google.com writes `<span id="footer"><div>links</div><p>© …</p></span>`
//! and the two blocks stayed nested inside the inline, painting on top of each other.

use std::collections::HashMap;

use megi_core::{Document, Namespace, NodeId};
use megi_css::{ComputedStyle, Display, Length};
use megi_layout::{BoxType, LayoutBox, Rect, layout_document};

fn block_style(width: Length) -> ComputedStyle {
    let mut style = ComputedStyle::initial();
    style.display = Display::Block;
    style.width = width;
    style
}

fn inline_style() -> ComputedStyle {
    let mut style = ComputedStyle::initial();
    style.display = Display::Inline;
    style
}

fn setup() -> (Document, HashMap<NodeId, ComputedStyle>, NodeId) {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    let p = doc.create_element(Namespace::Html, "p", vec![]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    doc.append_child(body, p);
    let mut styles = HashMap::new();
    styles.insert(html, block_style(Length::Auto));
    styles.insert(body, block_style(Length::Auto));
    styles.insert(p, block_style(Length::Px(400.0)));
    (doc, styles, p)
}

fn layout_tree(doc: &Document, styles: &HashMap<NodeId, ComputedStyle>) -> LayoutBox {
    layout_document(doc, styles, Rect::new(0.0, 0.0, 800.0, 600.0)).expect("layout")
}

fn find_by_id(box_node: &LayoutBox, id: NodeId) -> Option<&LayoutBox> {
    if box_node.node_id() == Some(id) && box_node.is_block() {
        return Some(box_node);
    }
    box_node.children.iter().find_map(|c| find_by_id(c, id))
}

fn subtree_has(box_node: &LayoutBox, id: NodeId) -> bool {
    box_node.node_id() == Some(id) || box_node.children.iter().any(|c| subtree_has(c, id))
}

/// `Some(true)` when the box is nested inside an inline box, `Some(false)` when it is
/// found outside any inline ancestor, `None` when it is not in this subtree.
fn enclosed_by_inline(box_node: &LayoutBox, id: NodeId) -> Option<bool> {
    if box_node.node_id() == Some(id) {
        return Some(false);
    }
    if matches!(box_node.box_type, BoxType::InlineNode(_)) && subtree_has(box_node, id) {
        return Some(true);
    }
    box_node
        .children
        .iter()
        .find_map(|c| enclosed_by_inline(c, id))
}

#[test]
fn block_child_of_an_inline_is_hoisted_into_the_block_container() {
    let (mut doc, mut styles, p) = setup();
    let span = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(p, span);
    doc.append_text(span, "before");
    let div = doc.create_element(Namespace::Html, "div", vec![]);
    doc.append_child(span, div);
    doc.append_text(span, "after");
    styles.insert(span, inline_style());
    let mut div_style = block_style(Length::Auto);
    div_style.height = Length::Px(50.0);
    styles.insert(div, div_style);

    let tree = layout_tree(&doc, &styles);
    let p_box = &tree.children[0].children[0];
    let div_box = find_by_id(p_box, div).expect("the div must be laid out");
    assert_eq!(
        enclosed_by_inline(p_box, div),
        Some(false),
        "the block must not stay inside an inline box (CSS 2.2 §9.2.1.1)"
    );
    assert!(
        (div_box.dimensions.content.x - p_box.dimensions.content.x).abs() < 0.5,
        "the hoisted block fills the container; x={}",
        div_box.dimensions.content.x
    );
    assert!(
        (div_box.dimensions.content.width - 400.0).abs() < 0.5,
        "the hoisted block is block-level; width={}",
        div_box.dimensions.content.width
    );
    assert!(
        (div_box.dimensions.content.height - 50.0).abs() < 0.5,
        "the declared height wins; height={}",
        div_box.dimensions.content.height
    );
    assert!(
        p_box.dimensions.content.height >= 50.0,
        "the container grows around the line boxes and the block; height={}",
        p_box.dimensions.content.height
    );
    let after_div = p_box.node_id() == Some(div)
        || p_box
            .children
            .iter()
            .skip_while(|c| !subtree_has(c, div))
            .skip(1)
            .any(|c| !matches!(c.box_type, BoxType::AnonymousBlock) || subtree_has(c, div));
    assert!(
        after_div || p_box.children.len() >= 2,
        "the split must leave sibling boxes around the block; children={}",
        p_box.children.len()
    );
}
