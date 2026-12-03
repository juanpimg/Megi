//! Collapsible white space must not inflate intrinsic widths (CSS Text 3 §4.1.1).

use std::collections::HashMap;

use megi_core::{Document, Namespace, NodeId};
use megi_css::{ComputedStyle, Display, Length, Position};
use megi_layout::{BoxType, LayoutBox, Rect, layout_document};

fn block() -> ComputedStyle {
    let mut style = ComputedStyle::initial();
    style.display = Display::Block;
    style
}

fn setup() -> (Document, HashMap<NodeId, ComputedStyle>, NodeId) {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    let mut styles = HashMap::new();
    styles.insert(html, block());
    styles.insert(body, block());
    (doc, styles, body)
}

fn find(root: &LayoutBox, node: NodeId) -> Option<&LayoutBox> {
    if matches!(root.box_type, BoxType::BlockNode(id) if id == node) {
        return Some(root);
    }
    root.children.iter().find_map(|child| find(child, node))
}

/// A 22-px icon-only button with the newlines/tabs MediaWiki puts between spans.
///
/// Before the fix, the whitespace-only nodes measured 76 px, so the button's
/// shrink-to-fit width became 96 px (Chrome: 22 px).
#[test]
fn whitespace_between_inline_spans_does_not_size_an_absolute_button() {
    let (mut doc, mut styles, body) = setup();
    let button = doc.create_element(Namespace::Html, "button", vec![]);
    doc.append_child(body, button);
    let mut button_style = block();
    button_style.position = Position::Absolute;
    button_style.left = Length::Px(0.0);
    button_style.min_width = Length::Px(22.0);
    button_style.font_size = 11.2;
    styles.insert(button, button_style);

    doc.append_text(button, "\n\t\t\t\t");
    let icon = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(button, icon);
    let mut icon_style = block();
    icon_style.display = Display::InlineBlock;
    icon_style.width = Length::Px(12.0);
    icon_style.height = Length::Px(12.0);
    styles.insert(icon, icon_style);
    doc.append_text(button, "\n\t\t\t\t");

    let hidden = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(button, hidden);
    let mut hidden_style = block();
    hidden_style.position = Position::Absolute;
    hidden_style.width = Length::Px(1.0);
    hidden_style.height = Length::Px(1.0);
    styles.insert(hidden, hidden_style);
    doc.append_text(
        hidden,
        "Alternar subsección Alta Edad Media (siglos V al X)",
    );

    let tree = layout_document(&doc, &styles, Rect::new(0.0, 0.0, 164.0, 600.0)).expect("layout");
    let button_box = find(&tree, button).expect("button box");
    let width = button_box.dimensions.content.width;
    assert!(
        (20.0..=24.0).contains(&width),
        "the icon-only button must shrink to its 12-px icon and 22-px min-width, got {width}"
    );
}
