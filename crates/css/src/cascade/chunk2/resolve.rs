//! Top-level cascade resolution entry points (split from `chunk2` for the
//! per-file size cap).

use super::*;

pub fn resolve_cascaded_properties<'a>(
    doc: &Document,
    node_id: NodeId,
    collection: &'a StyleCollection,
    inline_declarations: Option<&'a [Declaration]>,
) -> HashMap<String, &'a Declaration> {
    let mut candidates = Vec::new();
    collection.candidate_selectors(doc, node_id, &mut candidates);
    let mut best = resolve_base_cascaded_properties_for(
        doc,
        node_id,
        None,
        collection,
        inline_declarations,
        None,
        &candidates,
    );
    merge_container_rules_for(doc, node_id, None, collection, &mut best);
    apply_revert_for(doc, node_id, None, collection, &candidates, &mut best);
    apply_revert_layer_for(doc, node_id, None, collection, &candidates, &mut best);
    owned_declarations(best)
}

/// Resolves the cascaded property declarations for a pseudo-element (`::before`/`::after`)
/// targeting originating element `node_id`.
pub fn resolve_pseudo_cascaded_properties<'a>(
    doc: &Document,
    node_id: NodeId,
    pseudo: PseudoElement,
    collection: &'a StyleCollection,
) -> HashMap<String, &'a Declaration> {
    if !collection.may_have_pseudo_rules() {
        return HashMap::new();
    }
    let mut candidates = Vec::new();
    collection.candidate_selectors(doc, node_id, &mut candidates);
    resolve_pseudo_cascaded_with_candidates(doc, node_id, pseudo, collection, &candidates)
}
