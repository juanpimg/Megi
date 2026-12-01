//! Work-counter tests for the selector index in [`super::index`].
//!
//! The index is a *superset* filter: the equivalence tests
//! (`cascade::chunk5::tests::test_rule_index_matches_unindexed_cascade`) prove it never drops
//! a matching selector. These tests assert the other half of the contract — that the index
//! actually prunes work — because a filter that is correct but always empty is useless and a
//! regression towards "evaluate everything" is otherwise invisible.

use super::*;
use crate::Origin;
use megi_core::{Attribute, Namespace};

fn collection_with(css: &str) -> StyleCollection {
    let mut collection = crate::user_agent::create_user_agent_style_collection();
    collection.add_css(css, Origin::Author);
    collection
}

fn element_ids(doc: &Document) -> Vec<NodeId> {
    let mut ids = Vec::new();
    let mut stack = Vec::new();
    let mut child = doc.node(doc.root()).first_child;
    while let Some(child_id) = child {
        stack.push(child_id);
        child = doc.node(child_id).next_sibling;
    }
    while let Some(node_id) = stack.pop() {
        if doc.node(node_id).as_element().is_some() {
            ids.push(node_id);
        }
        let mut child = doc.node(node_id).last_child;
        while let Some(child_id) = child {
            stack.push(child_id);
            child = doc.node(child_id).prev_sibling;
        }
    }
    ids
}

/// Selectors are keyed by the attribute name of their rightmost compound (Selectors 4 §6.1),
/// so an element that lacks the attribute must never see the rule as a candidate.
///
/// Regression guard: attribute selectors used to fall into the always-evaluated `slow` bucket,
/// which made them 45 % of every candidate list on github.com (40 rules here would produce 40
/// candidates per element instead of zero).
#[test]
fn test_attribute_selectors_are_not_candidates_for_every_element() {
    let mut css = String::new();
    for knob in 0..40 {
        css.push_str("[data-knob-");
        css.push_str(&knob.to_string());
        css.push_str("] { color: red; }\n");
    }

    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    let plain = doc.create_element(Namespace::Html, "p", vec![]);
    let knob = doc.create_element(
        Namespace::Html,
        "p",
        vec![Attribute::new("data-knob-7", "on")],
    );
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    doc.append_child(body, plain);
    doc.append_child(body, knob);

    let collection = collection_with(&css);
    let first_attribute_rule = collection.rules.len() - 40;

    let mut candidates = Vec::new();
    collection.candidate_selectors(&doc, plain, &mut candidates);
    assert!(
        candidates
            .iter()
            .all(|c| (c.rule as usize) < first_attribute_rule),
        "an attribute selector reached an element without that attribute"
    );

    candidates.clear();
    collection.candidate_selectors(&doc, knob, &mut candidates);
    assert!(
        candidates
            .iter()
            .any(|c| (c.rule as usize) >= first_attribute_rule),
        "the element carrying the attribute must still surface the rule"
    );
}

/// `::before`/`::after` selectors live in their own bucket set, so the element pass never
/// evaluates them and the pseudo-element pass never evaluates element-only rules.
///
/// The split is exact rather than a heuristic: `CompoundSelector::matches` rejects compound
/// selectors that name a pseudo-element (Selectors 4 §3.1) and `matches_for_pseudo` requires
/// it, so the two passes can never contribute to each other.
#[test]
fn test_pseudo_element_selectors_are_indexed_apart() {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    let div = doc.create_element(Namespace::Html, "div", vec![]);
    let p = doc.create_element(Namespace::Html, "p", vec![]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    doc.append_child(body, div);
    doc.append_child(body, p);

    let collection = collection_with("div::before { content: \"b\"; } p { color: red; }");
    let pseudo_rule = (collection.rules.len() - 2) as u32;
    let element_rule = (collection.rules.len() - 1) as u32;

    let mut element = Vec::new();
    let mut pseudo = Vec::new();
    for node_id in element_ids(&doc) {
        element.clear();
        pseudo.clear();
        collection.candidate_selectors(&doc, node_id, &mut element);
        collection.pseudo_candidate_selectors(&doc, node_id, &mut pseudo);
        assert!(
            element.iter().all(|c| c.rule != pseudo_rule),
            "a pseudo-element selector reached the element candidate pass"
        );
        assert!(
            pseudo.iter().all(|c| c.rule != element_rule),
            "an element selector reached the pseudo-element candidate pass"
        );
    }
    // The pseudo-element selector must still surface for the element it styles.
    collection.pseudo_candidate_selectors(&doc, div, &mut pseudo);
    assert!(
        pseudo.iter().any(|c| c.rule == pseudo_rule),
        "the pseudo-element rule must be a candidate for its originating element"
    );
}
