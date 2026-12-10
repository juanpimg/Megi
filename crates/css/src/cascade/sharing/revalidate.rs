//! Context-selector revalidation for style sharing.
//!
//! Selectors that only read the subject element are covered by the attribute /
//! interaction-state equality in [`super::can_share`]. Everything else must
//! agree on both elements before a record is reused. Each selector's structural
//! risk is precomputed in the rule index, so revalidation never walks the
//! selector tree per comparison. A budget-exhausted match is not a proof of
//! non-match, so it also refuses sharing.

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
                .find(|(rule, selector, _, _)| *rule == entry.rule && *selector == entry.selector)
                .is_some_and(|&(_, _, matched, _)| matched)
        } else {
            let matched = rule.matches_selector(entry.selector as usize, doc, node, None);
            if crate::selector::match_budget_exhausted() {
                return None;
            }
            matched
        };
        context.push((entry.rule, entry.selector, matched, entry.risk));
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
    same_position: bool,
    same_ancestor_positions: bool,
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
            same_position,
            same_ancestor_positions,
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

/// Counts the first ancestor difference between two contexts (trace only).
fn count_context_diff(doc: &Document, node: NodeId, candidate: NodeId) {
    let mut left = doc.node(node).parent;
    let mut right = doc.node(candidate).parent;
    loop {
        match (left, right) {
            (Some(a), Some(b)) => {
                let (Some(ea), Some(eb)) = (doc.node(a).as_element(), doc.node(b).as_element())
                else {
                    crate::cascade::profile::bump(&crate::cascade::profile::SHARE_DIFF_TAG, 1);
                    return;
                };
                if ea.local_name != eb.local_name || ea.namespace != eb.namespace {
                    crate::cascade::profile::bump(&crate::cascade::profile::SHARE_DIFF_TAG, 1);
                    return;
                }
                let class_a = ea.get_attribute("class");
                let class_b = eb.get_attribute("class");
                if class_a != class_b {
                    crate::cascade::profile::bump(&crate::cascade::profile::SHARE_DIFF_CLASS, 1);
                    return;
                }
                let id_a = ea.get_attribute("id");
                let id_b = eb.get_attribute("id");
                if id_a != id_b {
                    crate::cascade::profile::bump(&crate::cascade::profile::SHARE_DIFF_ID, 1);
                    return;
                }
                if ea.attributes != eb.attributes {
                    crate::cascade::profile::bump(&crate::cascade::profile::SHARE_DIFF_ATTR, 1);
                    return;
                }
                left = doc.node(a).parent;
                right = doc.node(b).parent;
            }
            (None, None) => return,
            _ => {
                crate::cascade::profile::bump(&crate::cascade::profile::SHARE_DIFF_LEN, 1);
                return;
            }
        }
    }
}

/// Whether the proven equality of the two elements makes this selector's result
/// equal without evaluating it.
///
/// Safe selectors only read ancestor tags/attributes/state plus the subject's
/// own attributes/state. Subject-positional selectors additionally read the
/// subject's exact sibling/type position; ancestor-positional selectors read
/// every ancestor's position. Sibling and tree selectors are always evaluated.
fn skip_for_equivalence(
    risk: SharingRisk,
    same_ancestors: bool,
    same_position: bool,
    same_ancestor_positions: bool,
) -> bool {
    match risk {
        SharingRisk::Safe => same_ancestors,
        SharingRisk::SubjectPosition => same_ancestors && same_position,
        SharingRisk::AncestorPosition => same_ancestors && same_ancestor_positions,
        SharingRisk::Sibling | SharingRisk::Tree => false,
    }
}

/// Counts one evaluated unsafe selector by reason.
fn count_unsafe(risk: SharingRisk) {
    let counter = match risk {
        SharingRisk::SubjectPosition => &crate::cascade::profile::SHARE_UNSAFE_SUBJECT_POS,
        SharingRisk::AncestorPosition => &crate::cascade::profile::SHARE_UNSAFE_ANCESTOR_POS,
        SharingRisk::Sibling => &crate::cascade::profile::SHARE_UNSAFE_SIBLING,
        SharingRisk::Tree => &crate::cascade::profile::SHARE_UNSAFE_TREE,
        SharingRisk::Safe => &crate::cascade::profile::SHARE_UNSAFE_OTHER,
    };
    crate::cascade::profile::bump(counter, 1);
}

/// Cross-parent revalidation compares every context-dependent selector in the
/// union of both candidate lists on both elements. The union matters: an
/// ancestor-key Bloom prune can leave a matching selector out of one list, and
/// the other record would then carry declarations the first element must not get.
///
/// The source results were stored when it was recorded, so only the unmatched
/// side of each selector is evaluated; selectors pruned from a candidate list
/// are known not to match that element.
#[allow(clippy::too_many_arguments)]
fn revalidate_cross_parent(
    doc: &Document,
    collection: &StyleCollection,
    node: NodeId,
    entry: &SharingEntry,
    candidates: &[Candidate],
    node_context: u128,
    entry_context: u128,
    same_position: bool,
    same_ancestor_positions: bool,
) -> bool {
    let trace = crate::cascade::profile::enabled();
    let same_ancestors = entry_context == node_context;
    if trace && !same_ancestors {
        count_context_diff(doc, node, entry.node);
    }
    for candidate in candidates {
        let pair = (candidate.rule, candidate.selector);
        // Pairs present in both lists are compared by the loop below.
        if entry
            .context
            .iter()
            .any(|&(rule, selector, _, _)| (rule, selector) == pair)
        {
            continue;
        }
        let Some(selector) = selector_at(collection, pair) else {
            continue;
        };
        if !selector.depends_on_context() {
            continue;
        }
        if skip_for_equivalence(
            candidate.risk,
            same_ancestors,
            same_position,
            same_ancestor_positions,
        ) {
            if trace {
                crate::cascade::profile::bump(&crate::cascade::profile::SHARE_SKIP, 1);
            }
            continue;
        }
        if trace {
            if same_ancestors {
                crate::cascade::profile::bump(&crate::cascade::profile::SHARE_EVAL_UNSAFE, 1);
                count_unsafe(candidate.risk);
            } else {
                crate::cascade::profile::bump(&crate::cascade::profile::SHARE_EVAL_DIFF, 1);
            }
            crate::cascade::profile::bump(&crate::cascade::profile::SHARE_EVALS, 1);
        }
        // Absent from the source's candidate list, so it cannot match the source
        // (the index is a sound superset filter). A match here would diverge.
        if selector.matches(doc, node) || crate::selector::match_budget_exhausted() {
            return false;
        }
    }
    for &(rule, selector_index, source_matched, risk) in entry.context.iter() {
        let pair = (rule, selector_index);
        let in_node_list = candidates
            .iter()
            .any(|candidate| candidate.rule == rule && candidate.selector == selector_index);
        let node_matched = if in_node_list {
            let Some(selector) = selector_at(collection, pair) else {
                continue;
            };
            if skip_for_equivalence(risk, same_ancestors, same_position, same_ancestor_positions) {
                if trace {
                    crate::cascade::profile::bump(&crate::cascade::profile::SHARE_SKIP, 1);
                }
                continue;
            }
            if trace {
                if same_ancestors {
                    crate::cascade::profile::bump(&crate::cascade::profile::SHARE_EVAL_UNSAFE, 1);
                    count_unsafe(risk);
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
