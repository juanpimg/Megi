//! Shadow root model (WHATWG DOM §4.8).

use crate::{Attribute, Document, Namespace, NodeKind, ShadowRootMode};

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
fn distributes_light_children_to_matching_slots() {
    let mut doc = Document::new();
    let host = doc.create_element(Namespace::Html, "div", vec![]);
    let root = doc.attach_shadow(host, ShadowRootMode::Open).unwrap();
    let default_slot = doc.create_element(Namespace::Html, "slot", vec![]);
    let title_slot = doc.create_element(
        Namespace::Html,
        "slot",
        vec![Attribute::new("name", "title")],
    );
    doc.append_child(root, default_slot);
    doc.append_child(root, title_slot);
    let span = doc.create_element(Namespace::Html, "span", vec![]);
    let text = doc.create_text_node("hello");
    let named = doc.create_element(Namespace::Html, "b", vec![Attribute::new("slot", "title")]);
    let unmatched = doc.create_element(
        Namespace::Html,
        "i",
        vec![Attribute::new("slot", "unknown")],
    );
    for child in [span, text, named, unmatched] {
        doc.append_child(host, child);
    }
    assert_eq!(doc.assigned_nodes(default_slot), vec![span, text]);
    assert_eq!(doc.assigned_nodes(title_slot), vec![named]);
    assert_eq!(doc.assigned_slot(span), Some(default_slot));
    assert_eq!(doc.assigned_slot(text), Some(default_slot));
    assert_eq!(doc.assigned_slot(named), Some(title_slot));
    assert_eq!(doc.assigned_slot(unmatched), None);
}

#[test]
fn only_the_first_slot_with_a_name_receives_nodes() {
    let mut doc = Document::new();
    let host = doc.create_element(Namespace::Html, "div", vec![]);
    let root = doc.attach_shadow(host, ShadowRootMode::Open).unwrap();
    let first = doc.create_element(Namespace::Html, "slot", vec![]);
    let second = doc.create_element(Namespace::Html, "slot", vec![]);
    doc.append_child(root, first);
    doc.append_child(root, second);
    let child = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(host, child);
    assert_eq!(doc.assigned_nodes(first), vec![child]);
    assert!(doc.assigned_nodes(second).is_empty());
}

#[test]
fn slots_outside_a_shadow_tree_assign_nothing() {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let slot = doc.create_element(Namespace::Html, "slot", vec![]);
    let child = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, slot);
    doc.append_child(html, child);
    assert!(doc.assigned_nodes(slot).is_empty());
    assert_eq!(doc.assigned_slot(child), None);
}

#[test]
fn assigned_slot_is_hidden_for_closed_shadow_roots() {
    let mut doc = Document::new();
    let host = doc.create_element(Namespace::Html, "div", vec![]);
    let root = doc.attach_shadow(host, ShadowRootMode::Closed).unwrap();
    let slot = doc.create_element(Namespace::Html, "slot", vec![]);
    doc.append_child(root, slot);
    let child = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(host, child);
    // The slot still distributes internally, but the public accessor hides it.
    assert_eq!(doc.assigned_nodes(slot), vec![child]);
    assert_eq!(doc.assigned_slot(child), None);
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
