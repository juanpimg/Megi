//! Context-selector revalidation for style sharing.
//!
//! Selectors that only read the subject element are covered by the attribute /
//! interaction-state equality in [`super::can_share`]. Everything else
//! (combinators, structural pseudo-classes, `:has()`, `:empty`, `:lang`) must
//! agree on both elements before a record is reused. A budget-exhausted match is
//! not a proof of non-match, so it also refuses sharing.

use super::*;

/// Builds the context-dependent candidate results for `node`.
///
/// `source` is the proven result vector of an element already known to be
/// interchangeable with `node`: overlapping selectors keep that result, and a
/// selector absent from the source list cannot match either element, so it is
/// recorded as `false`. Without `source`, each context selector is evaluated.
pub(super) fn build_context(
    doc: &Document,
    collection: &StyleCollection,
    node: NodeId,
    candidates: &[Candidate],
    source: Option<&[ContextMatch]>,
) -> Option<(ContextResults, bool)> {
    let mut context = Vec::new();
    let mut shadowed = false;
    for entry in candidates {
        let Some(rule) = collection.rules.get(entry.rule as usize) else {
            continue;
        };
        if rule.shadow.is_some() {
            shadowed = true;
        }
        let Some(selector) = rule.selectors.selectors.get(entry.selector as usize) else {
            continue;
        };
        if !selector.depends_on_context() {
            continue;
        }
        let matched = if let Some(source) = source {
            source
                .iter()
                .find(|(rule, selector, _)| *rule == entry.rule && *selector == entry.selector)
                .is_some_and(|&(_, _, matched)| matched)
        } else {
            let matched = rule.matches_selector(entry.selector as usize, doc, node, None);
            if crate::selector::match_budget_exhausted() {
                return None;
            }
            matched
        };
        context.push((entry.rule, entry.selector, matched));
    }
    Some((context.into_boxed_slice(), shadowed))
}

/// Revalidates a record against `node`, using the cheap same-parent memo where
/// the ancestor chain is identical by construction.
#[allow(clippy::too_many_arguments)]
pub(super) fn revalidate(
    doc: &Document,
    collection: &StyleCollection,
    node: NodeId,
    entry: &SharingEntry,
    candidates: &[Candidate],
    same_parent: bool,
    node_context: u128,
    entry_context: u128,
    context_matches: &mut std::collections::HashSet<(u32, u32, NodeId)>,
) -> bool {
    let _match_scope = crate::selector::match_scope();
    if !same_parent {
        let trace = crate::cascade::profile::enabled();
        if trace {
            crate::cascade::profile::bump(&crate::cascade::profile::SHARE_CROSS, 1);
            crate::cascade::profile::bump(
                &crate::cascade::profile::SHARE_CTX,
                entry.context.len() as u64,
            );
            crate::cascade::profile::bump(
                &crate::cascade::profile::SHARE_CAND,
                candidates.len() as u64,
            );
        }
        return revalidate_cross_parent(
            doc,
            collection,
            node,
            entry,
            candidates,
            node_context,
            entry_context,
        );
    }
    let parent = doc.node(node).parent.unwrap_or(node);
    for candidate in candidates {
        let Some(rule) = collection.rules.get(candidate.rule as usize) else {
            continue;
        };
        let Some(selector) = rule.selectors.selectors.get(candidate.selector as usize) else {
            continue;
        };
        if !selector.depends_on_context() {
            continue;
        }
        // Equal siblings with the same parent see the same ancestor/sibling context
        // for selectors without sibling combinators or positional subject pseudos;
        // evaluate once per (selector, parent) instead of twice per sibling pair.
        if !selector.has_sibling_combinator() && !selector.subject_depends_on_position() {
            let key = (candidate.rule, candidate.selector, parent);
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
        if !same_context_match(doc, selector, node, entry.node) {
            return false;
        }
    }
    true
}

/// Cross-parent revalidation compares every context-dependent selector in the
/// union of both candidate lists on both elements. The union matters: an
/// ancestor-key Bloom prune can leave a matching selector out of one list, and
/// the other record would then carry declarations the first element must not get.
///
/// The source results were stored when it was recorded, so only the unmatched
/// side of each selector is evaluated; selectors pruned from a candidate list
/// are known not to match that element.
fn revalidate_cross_parent(
    doc: &Document,
    collection: &StyleCollection,
    node: NodeId,
    entry: &SharingEntry,
    candidates: &[Candidate],
    node_context: u128,
    entry_context: u128,
) -> bool {
    let trace = crate::cascade::profile::enabled();
    let same_ancestors = entry_context == node_context;
    for candidate in candidates {
        let pair = (candidate.rule, candidate.selector);
        // Pairs present in both lists are compared by the loop below.
        if entry
            .context
            .iter()
            .any(|&(rule, selector, _)| (rule, selector) == pair)
        {
            continue;
        }
        let Some(selector) = selector_at(collection, pair) else {
            continue;
        };
        if !selector.depends_on_context() {
            continue;
        }
        if same_ancestors && selector.cross_parent_safe() {
            if trace {
                crate::cascade::profile::bump(&crate::cascade::profile::SHARE_SKIP, 1);
            }
            continue;
        }
        if trace {
            if same_ancestors {
                crate::cascade::profile::bump(&crate::cascade::profile::SHARE_EVAL_UNSAFE, 1);
            } else {
                crate::cascade::profile::bump(&crate::cascade::profile::SHARE_EVAL_DIFF, 1);
            }
        }
        // Absent from the source's candidate list, so it cannot match the source
        // (the index is a sound superset filter). A match here would diverge.
        if trace {
            crate::cascade::profile::bump(&crate::cascade::profile::SHARE_EVALS, 1);
        }
        if selector.matches(doc, node) || crate::selector::match_budget_exhausted() {
            return false;
        }
    }
    for &(rule, selector_index, source_matched) in entry.context.iter() {
        let pair = (rule, selector_index);
        let in_node_list = candidates
            .iter()
            .any(|candidate| candidate.rule == rule && candidate.selector == selector_index);
        let node_matched = if in_node_list {
            let Some(selector) = selector_at(collection, pair) else {
                continue;
            };
            if same_ancestors && selector.cross_parent_safe() {
                if trace {
                    crate::cascade::profile::bump(&crate::cascade::profile::SHARE_SKIP, 1);
                }
                continue;
            }
            if trace {
                if same_ancestors {
                    crate::cascade::profile::bump(&crate::cascade::profile::SHARE_EVAL_UNSAFE, 1);
                } else {
                    crate::cascade::profile::bump(&crate::cascade::profile::SHARE_EVAL_DIFF, 1);
                }
                crate::cascade::profile::bump(&crate::cascade::profile::SHARE_EVALS, 1);
            }
            let matched = selector.matches(doc, node);
            if crate::selector::match_budget_exhausted() {
                return false;
            }
            matched
        } else {
            // The ancestor Bloom filter pruned this selector for `node`, so it
            // cannot match; the filter only ever produces false positives.
            false
        };
        if node_matched != source_matched {
            return false;
        }
    }
    true
}

/// Selector `pair` from a collection, if the collection still has it.
fn selector_at(collection: &StyleCollection, pair: (u32, u32)) -> Option<&ComplexSelector> {
    collection
        .rules
        .get(pair.0 as usize)?
        .selectors
        .selectors
        .get(pair.1 as usize)
}

/// Whether `selector` matches both elements the same way. A budget-exhausted
/// match is not proof either way, so it refuses sharing.
fn same_context_match(
    doc: &Document,
    selector: &ComplexSelector,
    node: NodeId,
    candidate: NodeId,
) -> bool {
    let matches_node = selector.matches(doc, node);
    if crate::selector::match_budget_exhausted() {
        return false;
    }
    let matches_candidate = selector.matches(doc, candidate);
    if crate::selector::match_budget_exhausted() {
        return false;
    }
    matches_node == matches_candidate
}
