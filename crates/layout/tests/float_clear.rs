//! `clear` on a float (CSS 2.2 §9.5.2).

use std::collections::HashMap;

use megi_core::{Document, Namespace, NodeId};
use megi_css::{Clear, ComputedStyle, Display, Float, Length};
use megi_layout::{BoxType, LayoutBox, Rect, layout_document};

fn block_style() -> ComputedStyle {
    let mut style = ComputedStyle::initial();
    style.display = Display::Block;
    style
}

fn float_style(side: Float, width: f32, height: f32) -> ComputedStyle {
    let mut style = block_style();
    style.width = Length::Px(width);
    style.height = Length::Px(height);
    style.float = side;
    style
}

fn add(
    doc: &mut Document,
    parent: NodeId,
    styles: &mut HashMap<NodeId, ComputedStyle>,
    style: ComputedStyle,
) -> NodeId {
    let id = doc.create_element(Namespace::Html, "div", vec![]);
    doc.append_child(parent, id);
    styles.insert(id, style);
    id
}

fn find(root: &LayoutBox, node: NodeId) -> Option<&LayoutBox> {
    if matches!(root.box_type, BoxType::BlockNode(id) if id == node) {
        return Some(root);
    }
    root.children.iter().find_map(|child| find(child, node))
}

#[test]
fn clear_right_stacks_a_second_float_below_the_first() {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    let mut styles = HashMap::new();
    styles.insert(html, block_style());
    styles.insert(body, block_style());

    let first = add(
        &mut doc,
        body,
        &mut styles,
        float_style(Float::Right, 100.0, 50.0),
    );
    let mut second_style = float_style(Float::Right, 100.0, 50.0);
    second_style.clear = Clear::Right;
    let second = add(&mut doc, body, &mut styles, second_style);

    let tree = layout_document(&doc, &styles, Rect::new(0.0, 0.0, 600.0, 400.0)).expect("layout");
    let first_box = find(&tree, first).expect("first float");
    let second_box = find(&tree, second).expect("second float");

    assert_eq!(first_box.dimensions.content.y, 0.0);
    assert!(
        (second_box.dimensions.content.y - 50.0).abs() < 0.01,
        "clear:right must move the second float below the first, got y={}",
        second_box.dimensions.content.y
    );
    assert_eq!(
        second_box.dimensions.content.x, 500.0,
        "still right-anchored"
    );
}
