//! CSS Transforms 1 §11 / Animations 1: `transform` is animatable and transitionable.

use megi_core::{Document, Namespace};
use megi_css::{Origin, StyleCollection, apply_animations_to_styles, resolve_document_styles};

fn page() -> (Document, megi_core::NodeId) {
    let mut doc = Document::new();
    let root = doc.root();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    doc.append_child(root, html);
    let div = doc.create_element(Namespace::Html, "div", vec![]);
    doc.append_child(html, div);
    (doc, div)
}

#[test]
fn transform_keyframes_interpolate() {
    let (doc, node) = page();
    let css = "@keyframes slide { from { transform: translateX(0px) } to { transform: translateX(100px) } }
               div { animation: slide 1000ms linear; }";
    let mut styles = resolve_document_styles(&doc, Some(css));
    let mut collection = StyleCollection::new();
    collection.add_css(css, Origin::Author);
    apply_animations_to_styles(&doc, &mut styles, &collection, 500.0);
    let transform = styles[&node].transform.expect("mid-animation transform");
    assert!(
        (transform.e - 50.0).abs() < 0.5,
        "translateX must interpolate to 50px, got {:?}",
        transform
    );
}

#[test]
fn transform_keyframes_back_to_identity_clear_the_matrix() {
    let (doc, node) = page();
    let css = "@keyframes shrink { from { transform: scale(2) } to { transform: none } }
               div { animation: shrink 1000ms linear; }";
    let mut styles = resolve_document_styles(&doc, Some(css));
    let mut collection = StyleCollection::new();
    collection.add_css(css, Origin::Author);
    apply_animations_to_styles(&doc, &mut styles, &collection, 500.0);
    let transform = styles[&node].transform.expect("scale is mid-way at 500ms");
    assert!(
        (transform.a - 1.5).abs() < 1e-3,
        "scale(2) -> none is 1.5 at 50%, got {:?}",
        transform
    );
}

#[test]
fn transform_is_transitionable() {
    let (mut doc, node) = page();
    let from_css = "div { transform: translateX(0px); transition: transform 1000ms linear; }";
    let to_css = "div { transform: translateX(40px); transition: transform 1000ms linear; }";
    let from = resolve_document_styles(&doc, Some(from_css));
    let mut styles = resolve_document_styles(&doc, Some(to_css));
    // Reuse the same document/node identity for the transition pass.
    let _ = &mut doc;
    let mut collection = StyleCollection::new();
    collection.add_css(to_css, Origin::Author);
    megi_css::cascade::apply_transitions_to_styles(&doc, &from, &mut styles, &collection, 500.0);
    let transform = styles[&node].transform.expect("transitioned transform");
    assert!(
        (transform.e - 20.0).abs() < 0.5,
        "transition must interpolate to 20px, got {:?}",
        transform
    );
}
