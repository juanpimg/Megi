//! `display: flow-root` must establish a block formatting context (CSS Display 3
//! §2.7), so its height encloses the floats it contains (CSS 2.2 §10.6.7).

use std::collections::HashMap;

use megi_core::{Document, Namespace, NodeId};
use megi_css::{ComputedStyle, Display, Float, Length};
use megi_layout::{BoxType, LayoutBox, Rect, layout_document};

fn block_style(width: Length, height: Length) -> ComputedStyle {
    let mut style = ComputedStyle::initial();
    style.display = Display::Block;
    style.width = width;
    style.height = height;
    style
}

fn setup() -> (Document, HashMap<NodeId, ComputedStyle>, NodeId) {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);

    let mut styles = HashMap::new();
    styles.insert(html, block_style(Length::Auto, Length::Auto));
    styles.insert(body, block_style(Length::Auto, Length::Auto));
    (doc, styles, body)
}

fn find_box(root: &LayoutBox, node_id: NodeId) -> Option<&LayoutBox> {
    let owns = match &root.box_type {
        BoxType::BlockNode(id) | BoxType::InlineNode(id) => *id == node_id,
        _ => false,
    };
    if owns {
        return Some(root);
    }
    root.children
        .iter()
        .find_map(|child| find_box(child, node_id))
}

/// CSS Display 3 §2.7: `flow-root` establishes a block formatting context, so its
/// height encloses the floats it contains (CSS 2.2 §10.6.7). IANA's
/// `#header { display: flow-root }` wraps a `float: left` logo and a `float: right`
/// menu; collapsing `flow-root` to `block` gave the header height 0 and the page's
/// heading overlapped the logo.
#[test]
fn a_flow_root_encloses_its_floats_but_a_block_does_not() {
    for (display, expected) in [(Display::FlowRoot, 40.0), (Display::Block, 0.0)] {
        let (mut doc, mut styles, body) = setup();
        let container = doc.create_element(Namespace::Html, "div", vec![]);
        doc.append_child(body, container);
        let mut container_style = block_style(Length::Auto, Length::Auto);
        container_style.display = display;
        styles.insert(container, container_style);

        let floated = doc.create_element(Namespace::Html, "div", vec![]);
        doc.append_child(container, floated);
        let mut float_style = block_style(Length::Px(50.0), Length::Px(40.0));
        float_style.float = Float::Left;
        styles.insert(floated, float_style);

        let root = layout_document(&doc, &styles, Rect::new(0.0, 0.0, 800.0, 600.0))
            .expect("layout must succeed");
        let laid_out = find_box(&root, container).expect("container must be laid out");
        assert!(
            (laid_out.dimensions.content.height - expected).abs() <= 0.001,
            "{display:?}: container height must be {expected}, got {}",
            laid_out.dimensions.content.height
        );
    }
}
