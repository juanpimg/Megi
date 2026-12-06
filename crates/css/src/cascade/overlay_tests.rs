//! Equivalence and caching tests for on-demand style overlays.
//!
//! Every on-demand read must be observationally identical to a cold full pass;
//! the overlay only changes *when* the style is computed, never its value.

use super::*;
use crate::Origin;
use crate::properties::{ComputedStyle, Display};
use megi_core::{Attribute, Document, Namespace, NodeId};

const CSS: &str = "
html { font-size: 20px; }
div.hidden { display: none; color: red; }
p.target { font-size: 1.5rem; color: green; }
span.deep { margin-left: 1em; }
p.visible { color: blue; }
";

fn collection() -> StyleCollection {
    let mut collection = crate::user_agent::create_user_agent_style_collection();
    collection.add_css(CSS, Origin::Author);
    collection
}

fn cold(doc: &Document, collection: &StyleCollection) -> HashMap<NodeId, ComputedStyle> {
    resolve_document_styles_from_collection(doc, collection).0
}

struct Fixture {
    doc: Document,
    html: NodeId,
    hidden: NodeId,
    hidden_p: NodeId,
    hidden_span: NodeId,
    visible: NodeId,
}

/// `html > body > (div.hidden > p.target > span.deep, p.visible)`
fn fixture() -> Fixture {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    let hidden = doc.create_element(
        Namespace::Html,
        "div",
        vec![Attribute::new("class", "hidden")],
    );
    let hidden_p = doc.create_element(
        Namespace::Html,
        "p",
        vec![Attribute::new("class", "target")],
    );
    let hidden_span = doc.create_element(
        Namespace::Html,
        "span",
        vec![Attribute::new("class", "deep")],
    );
    let visible = doc.create_element(
        Namespace::Html,
        "p",
        vec![Attribute::new("class", "visible")],
    );
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    doc.append_child(body, hidden);
    doc.append_child(hidden, hidden_p);
    doc.append_child(hidden_p, hidden_span);
    doc.append_child(body, visible);
    Fixture {
        doc,
        html,
        hidden,
        hidden_p,
        hidden_span,
        visible,
    }
}

/// The cold map with the whole `display: none` subtree removed (and optionally
/// the document element), standing in for a pass that never resolved it.
fn partial_map(
    cold: &HashMap<NodeId, ComputedStyle>,
    fixture: &Fixture,
    without_root: bool,
) -> HashMap<NodeId, ComputedStyle> {
    let mut partial = cold.clone();
    for node in [fixture.hidden, fixture.hidden_p, fixture.hidden_span] {
        partial.remove(&node);
    }
    if without_root {
        partial.remove(&fixture.html);
    }
    partial
}

#[test]
fn on_demand_style_inside_display_none_matches_the_cold_pass() {
    let f = fixture();
    let collection = collection();
    let cold = cold(&f.doc, &collection);
    assert_eq!(
        cold[&f.hidden].display,
        Display::None,
        "fixture must hide the subtree"
    );
    assert_eq!(
        cold[&f.hidden_p].font_size, 30.0,
        "fixture must exercise rem against the document element"
    );

    let committed = partial_map(&cold, &f, false);
    let mut overlay = StyleOverlay::new(&committed);
    for node in [f.hidden, f.hidden_p, f.hidden_span] {
        assert_eq!(
            overlay.style_of(&f.doc, &collection, node),
            cold.get(&node),
            "on-demand style diverged for {node:?}"
        );
    }
}

#[test]
fn on_demand_resolution_matches_the_cold_pass_for_every_element() {
    let f = fixture();
    let collection = collection();
    let cold = cold(&f.doc, &collection);
    // The root is missing too: `rem` must still resolve against it.
    let committed = partial_map(&cold, &f, true);
    let mut overlay = StyleOverlay::new(&committed);
    for node in f.doc.descendants_inclusive(f.doc.root()) {
        if f.doc.node(node).as_element().is_none() {
            continue;
        }
        assert_eq!(
            overlay.style_of(&f.doc, &collection, node),
            cold.get(&node),
            "on-demand style diverged for {node:?}"
        );
    }
}

#[test]
fn repeated_queries_hit_the_overlay() {
    let f = fixture();
    let collection = collection();
    let cold = cold(&f.doc, &collection);
    let committed = partial_map(&cold, &f, false);
    let mut overlay = StyleOverlay::new(&committed);

    let first = overlay.style_of(&f.doc, &collection, f.hidden_p).cloned();
    assert_eq!(overlay.resolve_calls(), 1);
    let cached_len = overlay.overlay_len();
    assert!(overlay.is_cached(f.hidden_p));

    let second = overlay.style_of(&f.doc, &collection, f.hidden_p).cloned();
    assert_eq!(first, second);
    assert_eq!(
        overlay.resolve_calls(),
        1,
        "the second query must be served from the overlay"
    );
    assert_eq!(overlay.overlay_len(), cached_len);
}

#[test]
fn queries_never_mutate_the_committed_map() {
    let f = fixture();
    let collection = collection();
    let cold = cold(&f.doc, &collection);
    let committed = partial_map(&cold, &f, true);
    let before = committed.clone();
    let mut overlay = StyleOverlay::new(&committed);
    for node in [f.hidden_span, f.hidden_p, f.hidden, f.visible, f.html] {
        assert!(overlay.style_of(&f.doc, &collection, node).is_some());
    }
    assert_eq!(committed, before, "the committed map must stay untouched");
}

#[test]
fn unresolved_parent_chain_resolves_top_down() {
    let f = fixture();
    let collection = collection();
    let cold = cold(&f.doc, &collection);
    let committed = partial_map(&cold, &f, false);
    let mut overlay = StyleOverlay::new(&committed);

    // The span's parent and grandparent are unresolved too: the whole chain
    // must be resolved in document order before the span can inherit correctly.
    let span = overlay
        .style_of(&f.doc, &collection, f.hidden_span)
        .cloned()
        .expect("span is an element");
    assert_eq!(Some(&span), cold.get(&f.hidden_span));
    assert!(overlay.is_cached(f.hidden));
    assert!(overlay.is_cached(f.hidden_p));
    assert!(overlay.is_cached(f.hidden_span));
    assert_eq!(overlay.overlay_len(), 3);
    assert_eq!(
        overlay.style_of(&f.doc, &collection, f.hidden),
        cold.get(&f.hidden)
    );
}

#[test]
fn committed_style_is_returned_without_overlay() {
    let f = fixture();
    let collection = collection();
    let cold = cold(&f.doc, &collection);
    let mut overlay = StyleOverlay::new(&cold);
    assert_eq!(
        overlay.style_of(&f.doc, &collection, f.visible),
        cold.get(&f.visible)
    );
    assert_eq!(overlay.overlay_len(), 0);
    assert_eq!(overlay.resolve_calls(), 0);
}

#[test]
fn non_element_nodes_have_no_style() {
    let mut f = fixture();
    let collection = collection();
    let body = f.doc.node(f.visible).parent.expect("visible has a parent");
    let text = f.doc.append_text(body, "hello").expect("text node");
    let cold = cold(&f.doc, &collection);
    let mut overlay = StyleOverlay::new(&cold);
    assert!(overlay.style_of(&f.doc, &collection, text).is_none());
    assert_eq!(overlay.overlay_len(), 0);
}
