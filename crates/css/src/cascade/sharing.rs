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
//! Megi starts strict and relaxes only with proof. Same-parent siblings share
//! after their context-dependent selectors are revalidated on both elements.
//! Different parents may share only when their computed-style keys are equal
//! (so inheritance matches) and the **union** of both candidate lists revalidates
//! identically; the union catches selectors pruned from one side by the ancestor
//! Bloom filter. `@container` rules disable sharing entirely because their
//! selectors are evaluated outside the candidate list revalidated here. Shadow
//! trees also stay same-parent. When in doubt, the element is not shared.

use super::*;

mod key;
mod revalidate;

use key::{context_key, state_mask, subject_key};
use revalidate::{build_context, revalidate};

/// Maximum number of sharing candidates kept in one resolution scratch.
///
/// Servo bounds its per-depth candidate list to ~32; Megi keeps one document-wide
/// move-to-front list because the subject hash rejects unrelated candidates in a
/// single comparison. 64 entries cover wide sibling groups while keeping the
/// linear scan trivial; the least recently used entry is dropped when full.
pub(crate) const MAX_SHARING_CANDIDATES: usize = 64;

/// One context-dependent selector result: `(rule, selector, matched)`.
type ContextMatch = (u32, u32, bool);

/// Context-dependent selector results for one element.
type ContextResults = Box<[ContextMatch]>;

/// One element whose computed record can be reused, with the inputs that make
/// cross-parent reuse checkable.
struct SharingEntry {
    node: NodeId,
    /// 128-bit hash of the subject inputs compared for sharing: namespace, local
    /// name, every attribute and the interaction-state mask.
    subject: u128,
    /// Interaction state (hover/focus/...) used for the exact comparison.
    state: u8,
    /// Ancestor-chain key used to skip context-selector evaluation: equal keys
    /// mean every safe selector reads the same ancestor inputs. Computed on the
    /// first cross-parent comparison so documents that only share siblings pay
    /// nothing for it.
    context_key: Option<u128>,
    /// Computed-style cache key of the element's parent, when it has one. Equal
    /// keys mean equal inherited styles, so children of different parents can
    /// share only when these keys agree.
    parent_key: Option<u128>,
    /// Context-dependent candidates of this element and their match results.
    /// Cross-parent revalidation must compare the union of both candidate lists,
    /// because an ancestor key can be pruned on one side of the comparison.
    context: ContextResults,
    /// A shadow-tree rule was part of the candidate list; cross-parent matching
    /// would evaluate it outside its origin, so such elements stay same-parent.
    shadowed: bool,
}

/// Move-to-front list of elements whose computed record can be reused.
pub(crate) struct SharingCache {
    /// Most recently used first; hits replace their entry with the shared node.
    candidates: Vec<SharingEntry>,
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
    /// `candidates` is the selector list the rule index produced for `node`;
    /// `parent_key` is the parent's computed-style cache key, which extends
    /// sharing to equal siblings under different but identically styled parents
    /// (table cells in different rows).
    pub(crate) fn lookup(
        &mut self,
        doc: &Document,
        collection: &StyleCollection,
        node: NodeId,
        parent_key: Option<u128>,
        candidates: &[Candidate],
        context_cache: &mut HashMap<NodeId, u128, FastBuildHasher>,
    ) -> Option<NodeId> {
        let state = state_mask(doc, node);
        let subject = subject_key(doc, node, state);
        let mut lookup = Lookup {
            node,
            subject,
            state,
            parent_key,
            context: None,
            context_cache,
        };
        let context_matches = &mut self.context_matches;
        let position = self.candidates.iter().position(|entry| {
            can_share(
                doc,
                collection,
                entry,
                &mut lookup,
                candidates,
                context_matches,
            )
        })?;
        #[cfg(test)]
        SHARING_HITS.with(|hits| hits.set(hits.get() + 1));
        let source = self.candidates.remove(position);
        let hit = source.node;
        // The shared node replaces the source entry: it is provably equivalent
        // and, being the latest sibling, is the cheapest candidate for the next
        // element in the same parent. Its context results follow from the proven
        // equivalence: overlapping selectors keep the source result and selectors
        // that only appear in the node's list were proven non-matching above.
        if let Some((context, shadowed)) =
            build_context(doc, collection, node, candidates, Some(&source.context))
        {
            self.insert_entry(SharingEntry {
                node,
                subject,
                state,
                context_key: lookup.context,
                parent_key,
                context,
                shadowed,
            });
        }
        Some(hit)
    }

    /// Records a cold-resolved `node` as a candidate for later elements.
    pub(crate) fn record(
        &mut self,
        doc: &Document,
        collection: &StyleCollection,
        node: NodeId,
        parent_key: Option<u128>,
        candidates: &[Candidate],
    ) {
        if !is_shareable(doc, node) {
            return;
        }
        let Some((context, shadowed)) = build_context(doc, collection, node, candidates, None)
        else {
            return;
        };
        let state = state_mask(doc, node);
        self.insert_entry(SharingEntry {
            node,
            subject: subject_key(doc, node, state),
            state,
            context_key: None,
            parent_key,
            context,
            shadowed,
        });
    }

    /// Inserts at the front, replacing any prior entry for the same node.
    fn insert_entry(&mut self, entry: SharingEntry) {
        if let Some(position) = self.candidates.iter().position(|c| c.node == entry.node) {
            self.candidates.remove(position);
        }
        self.candidates.insert(0, entry);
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

/// Per-lookup inputs: subject hash plus the lazily computed ancestor-chain key.
struct Lookup<'a> {
    node: NodeId,
    subject: u128,
    state: u8,
    parent_key: Option<u128>,
    context: Option<u128>,
    context_cache: &'a mut HashMap<NodeId, u128, FastBuildHasher>,
}

impl Lookup<'_> {
    /// Ancestor-chain key of the node being resolved, computed at most once.
    fn context(&mut self, doc: &Document) -> u128 {
        *self
            .context
            .get_or_insert_with(|| context_key(doc, self.node, self.context_cache))
    }
}

/// Whether `node`'s matching/cascade/compute inputs equal `entry`'s.
fn can_share(
    doc: &Document,
    collection: &StyleCollection,
    entry: &SharingEntry,
    lookup: &mut Lookup<'_>,
    candidates: &[Candidate],
    context_matches: &mut std::collections::HashSet<(u32, u32, NodeId)>,
) -> bool {
    let trace = crate::cascade::profile::enabled();
    if trace {
        crate::cascade::profile::bump(&crate::cascade::profile::SHARE_PROBES, 1);
    }
    let candidate = entry.node;
    if lookup.node == candidate || entry.subject != lookup.subject || entry.state != lookup.state {
        return false;
    }
    let same_parent = doc.node(lookup.node).parent == doc.node(candidate).parent;
    if !same_parent {
        // Inheritance and ancestor context must agree before a record can cross
        // parents. Equal style keys mean equal computed parent styles (the style
        // cache already relies on that for its own hits). Shadow trees are
        // excluded: their selectors only match with the right origin installed,
        // which revalidation cannot reproduce here.
        if doc.has_shadow_roots() {
            return false;
        }
        let Some(key) = lookup.parent_key else {
            return false;
        };
        if entry.parent_key != Some(key) {
            return false;
        }
        if entry.shadowed
            || candidates.iter().any(|candidate| {
                collection
                    .rules
                    .get(candidate.rule as usize)
                    .is_some_and(|rule| rule.shadow.is_some())
            })
        {
            return false;
        }
    }
    let (Some(element), Some(other)) = (
        doc.node(lookup.node).as_element(),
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
    if crate::state::is_modal(doc, lookup.node) || crate::state::is_modal(doc, candidate) {
        return false;
    }
    if trace {
        crate::cascade::profile::bump(&crate::cascade::profile::SHARE_STRONG, 1);
    }
    let node_context = if same_parent { 0 } else { lookup.context(doc) };
    let entry_context = if same_parent {
        0
    } else {
        match entry.context_key {
            Some(key) => key,
            None => context_key(doc, candidate, lookup.context_cache),
        }
    };
    revalidate(
        doc,
        collection,
        lookup.node,
        entry,
        candidates,
        same_parent,
        node_context,
        entry_context,
        context_matches,
    )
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

        let collection = StyleCollection::default();
        let mut cache = SharingCache::new();
        for &id in &ids {
            cache.record(&doc, &collection, id, None, &[]);
        }

        assert_eq!(cache.candidates.len(), MAX_SHARING_CANDIDATES);
        assert_eq!(cache.candidates[0].node, *ids.last().expect("last span"));
        assert!(
            !cache.candidates.iter().any(|entry| entry.node == ids[0]),
            "the oldest candidate is evicted"
        );
    }
}
