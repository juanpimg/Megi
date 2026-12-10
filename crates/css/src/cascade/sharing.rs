//! Style sharing: reuse an already computed style record for elements whose
//! matching, cascade and compute inputs are provably equal.
//!
//! Reference design (audit of Ladybird/Servo/Gecko):
//! - Servo/Gecko `style/sharing` keeps a small per-depth LRU of candidate elements
//!   and shares only when the parent style, local name/namespace, id absence,
//!   class list, style attribute, presentational hints and revalidation-selector
//!   results agree.
//! - Ladybird keeps a document-wide matched-declarations cache: identical records
//!   share one installed slot and recurring matched lists reuse their groups.
//!
//! Megi is deliberately stricter than both in v1: a candidate must have the *same
//! parent node*, so inheritance, `:lang`, ancestor combinators and `@container`
//! queries see the same ancestor chain by construction. Selectors that read tree
//! context (combinators, structural pseudo-classes, `:has()`, `:empty`, `:lang`)
//! are then revalidated against both elements; any mismatch falls back to the
//! full cascade. `@container` rules disable sharing entirely in v1 because their
//! selectors are evaluated outside the candidate list revalidated here. When in
//! doubt, the element is not shared.

use super::*;

/// Maximum number of sharing candidates kept in one resolution scratch.
///
/// Servo bounds its per-depth candidate list to ~32; Megi keeps one document-wide
/// move-to-front list because a candidate is only ever compared with a sibling
/// (same parent). 64 entries cover wide sibling groups while keeping the linear
/// scan trivial; the least recently used entry is dropped when the list is full.
pub(crate) const MAX_SHARING_CANDIDATES: usize = 64;

/// Move-to-front list of elements whose computed record can be reused.
pub(crate) struct SharingCache {
    /// Most recently used first; [`Self::record`] inserts at the front.
    candidates: Vec<NodeId>,
    /// Revalidation results for context-only selectors, keyed by rule/selector and
    /// parent. Siblings with equal attributes share the ancestor context; only
    /// selectors with sibling combinators or positional subject pseudos opt out.
    context_matches: std::collections::HashSet<(u32, u32, NodeId)>,
}

impl SharingCache {
    pub(crate) fn new() -> Self {
        Self {
            candidates: Vec::new(),
            context_matches: std::collections::HashSet::new(),
        }
    }

    /// Returns an already resolved element provably interchangeable with `node`.
    ///
    /// `candidates` is the selector list the rule index produced for `node`; it is
    /// also the list of the cached element because every index key (id/class/tag)
    /// and the ancestor chain are part of the equality test.
    pub(crate) fn lookup(
        &mut self,
        doc: &Document,
        collection: &StyleCollection,
        node: NodeId,
        candidates: &[Candidate],
    ) -> Option<NodeId> {
        let position = self.candidates.iter().position(|&candidate| {
            can_share(
                doc,
                collection,
                node,
                candidate,
                candidates,
                &mut self.context_matches,
            )
        })?;
        // Move-to-front keeps long runs of identical siblings at O(1) comparison.
        let hit = self.candidates.remove(position);
        self.candidates.insert(0, hit);
        #[cfg(test)]
        SHARING_HITS.with(|hits| hits.set(hits.get() + 1));
        Some(hit)
    }

    /// Records `node` as a candidate for its later siblings.
    pub(crate) fn record(&mut self, doc: &Document, node: NodeId) {
        if !is_shareable(doc, node) {
            return;
        }
        if let Some(position) = self.candidates.iter().position(|&c| c == node) {
            self.candidates.remove(position);
        }
        self.candidates.insert(0, node);
        self.candidates.truncate(MAX_SHARING_CANDIDATES);
    }
}

/// Whether `node` may ever be reused.
///
/// Elements with an id are unique match targets, `<template>` owns a separate
/// contents fragment and modal `<dialog>`s compute a backdrop colour outside the
/// shared record, so all three stay on the full path.
fn is_shareable(doc: &Document, node: NodeId) -> bool {
    let Some(element) = doc.node(node).as_element() else {
        return false;
    };
    element.get_attribute("id").is_none()
        && element.template_contents.is_none()
        && !crate::state::is_modal(doc, node)
}

/// Whether `node`'s matching/cascade/compute inputs equal `candidate`'s.
fn can_share(
    doc: &Document,
    collection: &StyleCollection,
    node: NodeId,
    candidate: NodeId,
    candidates: &[Candidate],
    context_matches: &mut std::collections::HashSet<(u32, u32, NodeId)>,
) -> bool {
    if node == candidate || doc.node(node).parent != doc.node(candidate).parent {
        return false;
    }
    let (Some(element), Some(other)) = (
        doc.node(node).as_element(),
        doc.node(candidate).as_element(),
    ) else {
        return false;
    };
    // Selectors read the element's name/namespace, its id and every attribute
    // (class, inline style, presentational hints, `data-megi-*` state, ...).
    if element.namespace != other.namespace || element.local_name != other.local_name {
        return false;
    }
    // An id makes the element a unique match target (Servo/Gecko never share ids).
    if element.get_attribute("id").is_some() || other.get_attribute("id").is_some() {
        return false;
    }
    if element.template_contents.is_some() || other.template_contents.is_some() {
        return false;
    }
    if element.attributes != other.attributes {
        return false;
    }
    // Modal dialogs also compute a `::backdrop` colour outside the record.
    if crate::state::is_modal(doc, node) || crate::state::is_modal(doc, candidate) {
        return false;
    }
    // Host interaction state (`:hover`, `:focus`, ...) is not an attribute.
    if state_mask(doc, node) != state_mask(doc, candidate) {
        return false;
    }
    revalidate(
        doc,
        collection,
        node,
        candidate,
        candidates,
        context_matches,
    )
}

/// Interaction-state bits the selector engine can read without an attribute.
fn state_mask(doc: &Document, node: NodeId) -> u8 {
    let mut mask = 0;
    if crate::state::is_focused(doc, node) {
        mask |= 1;
    }
    if crate::state::is_focus_visible(doc, node) {
        mask |= 2;
    }
    if crate::state::is_hovered(doc, node) {
        mask |= 4;
    }
    if crate::state::is_active(doc, node) {
        mask |= 8;
    }
    mask
}

/// Compares every context-dependent candidate selector on both elements.
///
/// Selectors that only read the subject element are covered by the
/// attribute/state equality above; the rest (`:first-child`, `:has()`, `p + p`,
/// ...) can differ between two otherwise identical siblings, so their match
/// result must agree before the record is reused. A budget-exhausted match is
/// not a proof of non-match, so it also refuses sharing.
fn revalidate(
    doc: &Document,
    collection: &StyleCollection,
    node: NodeId,
    candidate: NodeId,
    candidates: &[Candidate],
    context_matches: &mut std::collections::HashSet<(u32, u32, NodeId)>,
) -> bool {
    let _match_scope = crate::selector::match_scope();
    let parent = doc.node(node).parent.unwrap_or(node);
    for entry in candidates {
        let Some(rule) = collection.rules.get(entry.rule as usize) else {
            continue;
        };
        let Some(selector) = rule.selectors.selectors.get(entry.selector as usize) else {
            continue;
        };
        if !selector.depends_on_context() {
            continue;
        }
        // Equal siblings with the same parent see the same ancestor/sibling context
        // for selectors without sibling combinators or positional subject pseudos;
        // evaluate once per (selector, parent) instead of twice per sibling pair.
        if !selector.has_sibling_combinator() && !selector.subject_depends_on_position() {
            let key = (entry.rule, entry.selector, parent);
            if context_matches.contains(&key) {
                if crate::selector::match_budget_exhausted() {
                    return false;
                }
                continue;
            }
            let _ = selector.matches(doc, node);
            if crate::selector::match_budget_exhausted() {
                return false;
            }
            context_matches.insert(key);
            // Both siblings see the same result: false means the selector simply
            // does not contribute to either record, so sharing remains valid.
            continue;
        }
        let matches_node = selector.matches(doc, node);
        if crate::selector::match_budget_exhausted() {
            return false;
        }
        let matches_candidate = selector.matches(doc, candidate);
        if crate::selector::match_budget_exhausted() {
            return false;
        }
        if matches_node != matches_candidate {
            return false;
        }
    }
    true
}

#[cfg(test)]
thread_local! {
    /// Test-only count of records reused through [`SharingCache`].
    static SHARING_HITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn reset_sharing_hits() {
    SHARING_HITS.with(|hits| hits.set(0));
}

#[cfg(test)]
pub(crate) fn sharing_hits() -> usize {
    SHARING_HITS.with(std::cell::Cell::get)
}

#[cfg(test)]
mod tests {
    use super::*;
    use megi_core::{Attribute, Namespace};

    #[test]
    fn sharing_candidates_are_bounded_and_most_recent_first() {
        let mut doc = Document::new();
        let body = doc.create_element(Namespace::Html, "body", vec![]);
        doc.append_child(doc.root(), body);
        let mut ids = Vec::new();
        for _ in 0..(MAX_SHARING_CANDIDATES + 10) {
            let span =
                doc.create_element(Namespace::Html, "span", vec![Attribute::new("class", "x")]);
            doc.append_child(body, span);
            ids.push(span);
        }

        let mut cache = SharingCache::new();
        for &id in &ids {
            cache.record(&doc, id);
        }

        assert_eq!(cache.candidates.len(), MAX_SHARING_CANDIDATES);
        assert_eq!(cache.candidates[0], *ids.last().expect("last span"));
        assert!(
            !cache.candidates.contains(&ids[0]),
            "the oldest candidate is evicted"
        );
    }
}
