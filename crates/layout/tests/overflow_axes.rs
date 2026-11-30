//! CSS Overflow 3 §3: clipping is per axis (`overflow-x`/`overflow-y`).

use megi_core::{Attribute, Document, Namespace};
use megi_css::resolve_document_styles;
use megi_layout::{LayoutBox, Rect, layout_document};

fn element(
    doc: &mut Document,
    parent: megi_core::NodeId,
    name: &str,
    id: &str,
) -> megi_core::NodeId {
    let node = doc.create_element(Namespace::Html, name, vec![Attribute::new("id", id)]);
    doc.append_child(parent, node);
    node
}

/// `html > body > #clipper > #inner`
fn layout_for(clipper_css: &str) -> LayoutBox {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    doc.append_child(doc.root(), html);
    let body = element(&mut doc, html, "body", "b");
    element(&mut doc, body, "div", "clipper");
    let clipper = doc.node(body).first_child.expect("clipper");
    element(&mut doc, clipper, "div", "inner");
    let css = format!(
        "body {{ margin:0 }} #clipper {{ width:100px; height:50px; {clipper_css} }} \
         #inner {{ width:300px; height:300px }}"
    );
    let styles = resolve_document_styles(&doc, Some(&css));
    layout_document(&doc, &styles, Rect::new(0.0, 0.0, 800.0, 600.0)).expect("layout")
}

fn inner_box(tree: &LayoutBox) -> &LayoutBox {
    &tree.children[0].children[0].children[0]
}

/// A non-clipped axis must stay effectively unbounded (content can be anywhere).
const UNBOUNDED: f32 = 1000.0;

#[test]
fn overflow_x_hidden_clips_width_and_leaves_height_visible() {
    let tree = layout_for("overflow-x: hidden");
    let clip = inner_box(&tree)
        .clip
        .expect("inner inherits the horizontal clip");
    assert!((clip.width - 100.0).abs() < 0.5, "width={}", clip.width);
    assert!(
        clip.height > UNBOUNDED,
        "height must stay unbounded: {}",
        clip.height
    );
}

#[test]
fn overflow_y_auto_clips_height_and_leaves_width_visible() {
    let tree = layout_for("overflow-y: auto");
    let clip = inner_box(&tree)
        .clip
        .expect("inner inherits the vertical clip");
    assert!((clip.height - 50.0).abs() < 0.5, "height={}", clip.height);
    assert!(
        clip.width > UNBOUNDED,
        "width must stay unbounded: {}",
        clip.width
    );
}

#[test]
fn two_value_shorthand_clips_each_axis_independently() {
    let tree = layout_for("overflow: hidden auto");
    let clip = inner_box(&tree).clip.expect("inner inherits both clips");
    assert!((clip.width - 100.0).abs() < 0.5, "width={}", clip.width);
    assert!((clip.height - 50.0).abs() < 0.5, "height={}", clip.height);
}
