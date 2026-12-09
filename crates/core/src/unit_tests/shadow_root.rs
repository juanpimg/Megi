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
fn retargets_event_targets_across_shadow_boundaries() {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    doc.append_child(doc.root(), html);
    let host = doc.create_element(Namespace::Html, "div", vec![]);
    doc.append_child(html, host);
    let root = doc.attach_shadow(host, ShadowRootMode::Open).unwrap();
    let inner = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(root, inner);
    // Observers outside the shadow tree see the host instead of the inner node.
    assert_eq!(doc.retarget(doc.root(), inner), host);
    assert_eq!(doc.retarget(html, inner), host);
    // Observers inside the same shadow tree see the real target.
    assert_eq!(doc.retarget(root, inner), inner);
    assert_eq!(doc.retarget(inner, inner), inner);
    // Light-DOM targets are never retargeted.
    assert_eq!(doc.retarget(doc.root(), host), host);
}

#[test]
fn retargeting_crosses_nested_shadow_roots_one_boundary_at_a_time() {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    doc.append_child(doc.root(), html);
    let outer_host = doc.create_element(Namespace::Html, "div", vec![]);
    doc.append_child(html, outer_host);
    let outer_root = doc
        .attach_shadow(outer_host, ShadowRootMode::Open)
        .unwrap();
    let inner_host = doc.create_element(Namespace::Html, "section", vec![]);
    doc.append_child(outer_root, inner_host);
    let inner_root = doc
        .attach_shadow(inner_host, ShadowRootMode::Open)
        .unwrap();
    let target = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(inner_root, target);
    assert_eq!(doc.retarget(doc.root(), target), outer_host);
    assert_eq!(doc.retarget(outer_root, target), inner_host);
    assert_eq!(doc.retarget(inner_root, target), target);
}

#[test]
fn manual_slot_assignment_overrides_automatic_distribution() {
    let mut doc = Document::new();
    let host = doc.create_element(Namespace::Html, "div", vec![]);
    let root = doc.attach_shadow(host, ShadowRootMode::Open).unwrap();
    let named = doc.create_element(
        Namespace::Html,
        "slot",
        vec![Attribute::new("name", "title")],
    );
    let default_slot = doc.create_element(Namespace::Html, "slot", vec![]);
    doc.append_child(root, named);
    doc.append_child(root, default_slot);
    let span = doc.create_element(Namespace::Html, "span", vec![]);
    let bold = doc.create_element(
        Namespace::Html,
        "b",
        vec![Attribute::new("slot", "title")],
    );
    doc.append_child(host, span);
    doc.append_child(host, bold);
    // `named.assign(span)` claims the span before automatic distribution.
    doc.assign_slot(named, vec![span]).unwrap();
    assert_eq!(doc.assigned_slot(span), Some(named));
    assert_eq!(doc.assigned_nodes(named), vec![span, bold]);
    assert!(doc.assigned_nodes(default_slot).is_empty());
    // Assigning an empty list restores the automatic distribution.
    doc.assign_slot(named, Vec::new()).unwrap();
    assert_eq!(doc.assigned_slot(span), Some(default_slot));
    assert_eq!(doc.assigned_nodes(named), vec![bold]);
    assert_eq!(doc.assigned_nodes(default_slot), vec![span]);
}

#[test]
fn only_the_first_manual_slot_claims_a_node() {
    let mut doc = Document::new();
    let host = doc.create_element(Namespace::Html, "div", vec![]);
    let root = doc.attach_shadow(host, ShadowRootMode::Open).unwrap();
    let first = doc.create_element(Namespace::Html, "slot", vec![]);
    let second = doc.create_element(Namespace::Html, "slot", vec![]);
    doc.append_child(root, first);
    doc.append_child(root, second);
    let child = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(host, child);
    doc.assign_slot(first, vec![child]).unwrap();
    doc.assign_slot(second, vec![child]).unwrap();
    assert_eq!(doc.assigned_nodes(first), vec![child]);
    assert!(doc.assigned_nodes(second).is_empty());
    assert_eq!(doc.assigned_slot(child), Some(first));
}

#[test]
fn assigning_a_non_slot_is_rejected() {
    let mut doc = Document::new();
    let span = doc.create_element(Namespace::Html, "span", vec![]);
    assert!(doc.assign_slot(span, Vec::new()).is_err());
}

#[test]
fn composed_children_flatten_shadow_trees_and_slots() {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    doc.append_child(doc.root(), html);
    let host = doc.create_element(Namespace::Html, "div", vec![]);
    doc.append_child(html, host);
    let root = doc.attach_shadow(host, ShadowRootMode::Open).unwrap();
    let slot = doc.create_element(Namespace::Html, "slot", vec![]);
    doc.append_child(root, slot);
    let light = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(host, light);
    // The host presents its shadow tree, and the slot presents its light child.
    assert_eq!(doc.composed_children(host), vec![slot]);
    assert_eq!(doc.composed_children(slot), vec![light]);
    // A plain node keeps its regular children.
    assert_eq!(doc.composed_children(html), vec![host]);
}

#[test]
fn composed_children_keep_unassigned_light_children_out_and_use_fallback() {
    let mut doc = Document::new();
    let host = doc.create_element(Namespace::Html, "div", vec![]);
    let root = doc.attach_shadow(host, ShadowRootMode::Open).unwrap();
    let slot = doc.create_element(
        Namespace::Html,
        "slot",
        vec![Attribute::new("name", "named")],
    );
    doc.append_child(root, slot);
    let fallback = doc.create_element(Namespace::Html, "b", vec![]);
    doc.append_child(slot, fallback);
    let unmatched = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(host, unmatched);
    // Nothing matches the named slot, so it shows its fallback content.
    assert_eq!(doc.composed_children(slot), vec![fallback]);
    assert_eq!(doc.composed_children(host), vec![slot]);
}

#[test]
fn recorded_distribution_survives_flattening() {
    let mut doc = Document::new();
    let host = doc.create_element(Namespace::Html, "div", vec![]);
    let root = doc.attach_shadow(host, ShadowRootMode::Open).unwrap();
    let slot = doc.create_element(Namespace::Html, "slot", vec![]);
    doc.append_child(root, slot);
    let child = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(host, child);
    assert_eq!(doc.slotted_slot(child), Some(slot));
    doc.record_slot_distribution();
    // Materializing the tree drops the live relationships but keeps the record.
    doc.clear_shadow_roots();
    assert_eq!(doc.shadow_root(host), None);
    assert_eq!(doc.slotted_slot(child), Some(slot));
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
