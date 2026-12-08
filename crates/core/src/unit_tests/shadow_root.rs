//! Shadow root model (WHATWG DOM §4.8).

use crate::{Document, Namespace, NodeKind, ShadowRootMode};

#[test]
fn attach_shadow_registers_a_fragment_host_pair() {
    let mut doc = Document::new();
    let host = doc.create_element(Namespace::Html, "div", vec![]);
    let root = doc.attach_shadow(host, ShadowRootMode::Open).unwrap();
    assert_eq!(doc.shadow_root(host), Some(root));
    assert_eq!(doc.shadow_host(root), Some(host));
    assert!(matches!(doc.node(root).kind, NodeKind::DocumentFragment));
    assert_eq!(
        doc.shadow_root_data(host).unwrap().mode,
        ShadowRootMode::Open
    );
}

#[test]
fn a_host_has_at_most_one_shadow_root() {
    let mut doc = Document::new();
    let host = doc.create_element(Namespace::Html, "div", vec![]);
    let root = doc.attach_shadow(host, ShadowRootMode::Open).unwrap();
    assert!(doc.attach_shadow(host, ShadowRootMode::Closed).is_err());
    assert_eq!(doc.shadow_root(host), Some(root));
    assert_eq!(
        doc.shadow_root_data(host).unwrap().mode,
        ShadowRootMode::Open
    );
}

#[test]
fn only_elements_host_shadow_roots() {
    let mut doc = Document::new();
    let root = doc.root();
    assert!(doc.attach_shadow(root, ShadowRootMode::Open).is_err());
    let text = doc.create_text_node("x");
    assert!(doc.attach_shadow(text, ShadowRootMode::Open).is_err());
}

#[test]
fn shadow_tree_is_separate_from_light_children() {
    let mut doc = Document::new();
    let host = doc.create_element(Namespace::Html, "div", vec![]);
    let light = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(host, light);
    let root = doc.attach_shadow(host, ShadowRootMode::Open).unwrap();
    let inside = doc.create_element(Namespace::Html, "b", vec![]);
    doc.append_child(root, inside);
    assert_eq!(doc.children(host).collect::<Vec<_>>(), vec![light]);
    assert_eq!(doc.children(root).collect::<Vec<_>>(), vec![inside]);
}
