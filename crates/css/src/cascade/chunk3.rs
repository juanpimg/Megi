#[allow(unused_imports)]
use super::*;

pub(crate) fn resolve_pseudo_cascaded_with_candidates<'a>(
    doc: &Document,
    node_id: NodeId,
    pseudo: PseudoElement,
    collection: &'a StyleCollection,
    candidates: &[Candidate],
) -> HashMap<String, &'a Declaration> {
    let mut best = resolve_base_cascaded_properties_for(
        doc,
        node_id,
        Some(pseudo),
        collection,
        None,
        None,
        candidates,
    );
    merge_container_rules_for(doc, node_id, Some(pseudo), collection, &mut best);
    apply_revert_for(
        doc,
        node_id,
        Some(pseudo),
        collection,
        candidates,
        &mut best,
    );
    apply_revert_layer_for(
        doc,
        node_id,
        Some(pseudo),
        collection,
        candidates,
        &mut best,
    );
    owned_declarations(best)
}

pub(crate) fn resolve_base_cascaded_properties<'a>(
    doc: &Document,
    node_id: NodeId,
    collection: &'a StyleCollection,
    inline_declarations: Option<&'a [Declaration]>,
    candidates: &[Candidate],
) -> HashMap<&'a str, MatchedDeclaration<'a>, FastBuildHasher> {
    resolve_base_cascaded_properties_for(
        doc,
        node_id,
        None,
        collection,
        inline_declarations,
        None,
        candidates,
    )
}

pub(crate) fn resolve_base_cascaded_properties_for<'a>(
    doc: &Document,
    node_id: NodeId,
    pseudo: Option<PseudoElement>,
    collection: &'a StyleCollection,
    inline_declarations: Option<&'a [Declaration]>,
    presentational_hints: Option<&'a [Declaration]>,
    candidates: &[Candidate],
) -> HashMap<&'a str, MatchedDeclaration<'a>, FastBuildHasher> {
    let _match_scope = crate::selector::match_scope();
    let mut best_candidates: HashMap<&'a str, MatchedDeclaration<'a>, FastBuildHasher> =
        HashMap::with_hasher(FastBuildHasher);

    for candidate in candidates {
        let rule = &collection.rules[candidate.rule as usize];
        let selector = &rule.selectors.selectors[candidate.selector as usize];
        if selector_matches(selector, doc, node_id, pseudo) {
            let spec = selector.specificity();
            for (declaration_order, decl) in rule.declarations.iter().enumerate() {
                let origin_importance = CascadeOriginImportance::new(rule.origin, decl.important);
                let candidate = MatchedDeclaration {
                    declaration: decl,
                    origin_importance,
                    layer_rank: rule.layer_rank,
                    specificity: spec,
                    source_order: rule.source_order,
                    declaration_order: declaration_order as u32,
                };

                match best_candidates.entry(decl.name.as_str()) {
                    std::collections::hash_map::Entry::Occupied(mut occupied) => {
                        if candidate > *occupied.get() {
                            occupied.insert(candidate);
                        }
                    }
                    std::collections::hash_map::Entry::Vacant(vacant) => {
                        vacant.insert(candidate);
                    }
                }
            }
        }
    }

    // 1.5. Presentational hints (WHATWG HTML §15.2): a distinct origin tier below
    //       author/user rules but above the UA stylesheet. Pseudo-elements never inherit
    //       the originating element's attributes.
    if pseudo.is_none()
        && let Some(hints) = presentational_hints
    {
        apply_presentational_hints(hints, &mut best_candidates);
    }

    if pseudo.is_none()
        && let Some(inline_decls) = inline_declarations
    {
        let inline_specificity = Specificity::new(100_000, 0, 0);
        let inline_source_order = collection.next_source_order + 10_000;
        for (declaration_order, decl) in inline_decls.iter().enumerate() {
            let origin_importance = CascadeOriginImportance::new(Origin::Author, decl.important);
            let candidate = MatchedDeclaration {
                declaration: decl,
                origin_importance,
                layer_rank: UNLAYERED_LAYER,
                specificity: inline_specificity,
                source_order: inline_source_order,
                declaration_order: declaration_order as u32,
            };

            match best_candidates.entry(decl.name.as_str()) {
                std::collections::hash_map::Entry::Occupied(mut occupied) => {
                    if candidate > *occupied.get() {
                        occupied.insert(candidate);
                    }
                }
                std::collections::hash_map::Entry::Vacant(vacant) => {
                    vacant.insert(candidate);
                }
            }
        }
    }

    best_candidates
}

#[cfg(test)]
pub(crate) fn resolve_cascaded_properties_from_candidates<'a>(
    doc: &Document,
    node_id: NodeId,
    collection: &'a StyleCollection,
    inline_declarations: Option<&'a [Declaration]>,
    candidates: &[Candidate],
) -> HashMap<String, &'a Declaration> {
    owned_declarations(resolve_base_cascaded_properties(
        doc,
        node_id,
        collection,
        inline_declarations,
        candidates,
    ))
}

pub(crate) fn merge_container_rules_for<'a>(
    doc: &Document,
    node_id: NodeId,
    pseudo: Option<PseudoElement>,
    collection: &'a StyleCollection,
    best: &mut HashMap<&'a str, MatchedDeclaration<'a>, FastBuildHasher>,
) {
    if collection.container_rules.is_empty() {
        return;
    }
    for container_rule in &collection.container_rules {
        let rule = &container_rule.rule;
        for selector in &rule.selectors.selectors {
            if !selector_matches(selector, doc, node_id, pseudo) {
                continue;
            }
            let Some((size, container_style)) =
                crate::container::matching_size(doc, node_id, &container_rule.query, collection)
            else {
                continue;
            };
            if !crate::container::evaluate(&container_rule.query, &size, &container_style) {
                continue;
            }
            let specificity = selector.specificity();
            for (declaration_order, decl) in rule.declarations.iter().enumerate() {
                let origin_importance = CascadeOriginImportance::new(rule.origin, decl.important);
                let candidate = MatchedDeclaration {
                    declaration: decl,
                    origin_importance,
                    layer_rank: rule.layer_rank,
                    specificity,
                    source_order: rule.source_order,
                    declaration_order: declaration_order as u32,
                };
                match best.entry(decl.name.as_str()) {
                    std::collections::hash_map::Entry::Occupied(mut occupied) => {
                        if candidate > *occupied.get() {
                            occupied.insert(candidate);
                        }
                    }
                    std::collections::hash_map::Entry::Vacant(vacant) => {
                        vacant.insert(candidate);
                    }
                }
            }
        }
    }
}

pub(crate) fn is_revert_layer(declaration: &Declaration) -> bool {
    declaration
        .raw_value
        .trim()
        .eq_ignore_ascii_case("revert-layer")
}

pub(crate) fn is_revert(declaration: &Declaration) -> bool {
    declaration.raw_value.trim().eq_ignore_ascii_case("revert")
}

fn origin_of(origin_importance: CascadeOriginImportance) -> Origin {
    match origin_importance {
        CascadeOriginImportance::PresentationalHint
        | CascadeOriginImportance::UserAgentNormal
        | CascadeOriginImportance::UserAgentImportant => Origin::UserAgent,
        CascadeOriginImportance::UserNormal | CascadeOriginImportance::UserImportant => {
            Origin::User
        }
        CascadeOriginImportance::AuthorNormal | CascadeOriginImportance::AuthorImportant => {
            Origin::Author
        }
    }
}

pub(crate) fn is_important(origin_importance: CascadeOriginImportance) -> bool {
    matches!(
        origin_importance,
        CascadeOriginImportance::AuthorImportant
            | CascadeOriginImportance::UserImportant
            | CascadeOriginImportance::UserAgentImportant
    )
}

pub(crate) fn apply_revert_layer_for<'a>(
    doc: &Document,
    node_id: NodeId,
    pseudo: Option<PseudoElement>,
    collection: &'a StyleCollection,
    candidates: &[Candidate],
    best: &mut HashMap<&'a str, MatchedDeclaration<'a>, FastBuildHasher>,
) {
    if !collection.has_revert_layer && collection.index.indexed_rules == collection.rules.len() {
        return;
    }
    let losers: Vec<&'a str> = best
        .iter()
        .filter(|(_, matched)| is_revert_layer(matched.declaration))
        .map(|(name, _)| *name)
        .collect();
    for property in losers {
        let Some(winner) = best.get(property).cloned() else {
            continue;
        };
        let important = is_important(winner.origin_importance);
        let mut matched: Vec<MatchedDeclaration<'a>> = Vec::new();

        for candidate in candidates {
            let Some(rule) = collection.rules.get(candidate.rule as usize) else {
                continue;
            };
            let Some(selector) = rule.selectors.selectors.get(candidate.selector as usize) else {
                continue;
            };
            if !selector_matches(selector, doc, node_id, pseudo) {
                continue;
            }
            let specificity = selector.specificity();
            for (declaration_order, declaration) in rule.declarations.iter().enumerate() {
                if declaration.name != property {
                    continue;
                }
                let origin_importance =
                    CascadeOriginImportance::new(rule.origin, declaration.important);
                if origin_importance != winner.origin_importance {
                    continue;
                }
                matched.push(MatchedDeclaration {
                    declaration,
                    origin_importance,
                    layer_rank: rule.layer_rank,
                    specificity,
                    source_order: rule.source_order,
                    declaration_order: declaration_order as u32,
                });
            }
        }
        for container_rule in &collection.container_rules {
            let rule = &container_rule.rule;
            let Some((size, container_style)) =
                crate::container::matching_size(doc, node_id, &container_rule.query, collection)
            else {
                continue;
            };
            if !crate::container::evaluate(&container_rule.query, &size, &container_style) {
                continue;
            }
            for selector in &rule.selectors.selectors {
                if !selector_matches(selector, doc, node_id, pseudo) {
                    continue;
                }
                let specificity = selector.specificity();
                for (declaration_order, declaration) in rule.declarations.iter().enumerate() {
                    if declaration.name != property {
                        continue;
                    }
                    let origin_importance =
                        CascadeOriginImportance::new(rule.origin, declaration.important);
                    if origin_importance != winner.origin_importance {
                        continue;
                    }
                    matched.push(MatchedDeclaration {
                        declaration,
                        origin_importance,
                        layer_rank: rule.layer_rank,
                        specificity,
                        source_order: rule.source_order,
                        declaration_order: declaration_order as u32,
                    });
                }
            }
        }
        matched.sort_by(|a, b| b.cmp(a));
        let mut replacement = None;
        for candidate in matched {
            if candidate.layer_rank == winner.layer_rank {
                continue;
            }
            let lower_priority = if important {
                candidate.layer_rank > winner.layer_rank
            } else {
                candidate.layer_rank < winner.layer_rank
            };
            if lower_priority {
                replacement = Some(candidate);
                break;
            }
        }
        match replacement {
            Some(candidate) if !is_revert_layer(candidate.declaration) => {
                best.insert(property, candidate);
            }
            _ => {
                best.remove(property);
            }
        }
    }
}

/// Applies CSS-wide `revert` (CSS Cascade 4 §7.3.4): a winning declaration from one origin
/// rolls back to the value that origin would have had if the containing origin had declared
/// nothing. Author `revert` therefore falls back to user/UA styles for that property.
pub(crate) fn apply_revert_for<'a>(
    doc: &Document,
    node_id: NodeId,
    pseudo: Option<PseudoElement>,
    collection: &'a StyleCollection,
    candidates: &[Candidate],
    best: &mut HashMap<&'a str, MatchedDeclaration<'a>, FastBuildHasher>,
) {
    let losers: Vec<&'a str> = best
        .iter()
        .filter(|(_, matched)| is_revert(matched.declaration))
        .map(|(name, _)| *name)
        .collect();
    for property in losers {
        let Some(winner) = best.get(property).cloned() else {
            continue;
        };
        let reverted_origin = origin_of(winner.origin_importance);
        let important = is_important(winner.origin_importance);
        let mut matched: Vec<MatchedDeclaration<'a>> = Vec::new();
        for candidate in candidates {
            let Some(rule) = collection.rules.get(candidate.rule as usize) else {
                continue;
            };
            let Some(selector) = rule.selectors.selectors.get(candidate.selector as usize) else {
                continue;
            };
            if !selector_matches(selector, doc, node_id, pseudo) {
                continue;
            }
            for (declaration_order, declaration) in rule.declarations.iter().enumerate() {
                if declaration.name != property || is_revert(declaration) {
                    continue;
                }
                let origin_importance =
                    CascadeOriginImportance::new(rule.origin, declaration.important);
                if origin_of(origin_importance) == reverted_origin
                    || is_important(origin_importance) != important
                {
                    continue;
                }
                matched.push(MatchedDeclaration {
                    declaration,
                    origin_importance,
                    layer_rank: rule.layer_rank,
                    specificity: selector.specificity(),
                    source_order: rule.source_order,
                    declaration_order: declaration_order as u32,
                });
            }
        }
        matched.sort_by(|a, b| b.cmp(a));
        match matched.into_iter().next() {
            Some(candidate) => {
                best.insert(property, candidate);
            }
            None => {
                best.remove(property);
            }
        }
    }
}

pub(crate) fn owned_declarations<'a>(
    best: HashMap<&'a str, MatchedDeclaration<'a>, FastBuildHasher>,
) -> HashMap<String, &'a Declaration> {
    best.into_iter()
        .map(|(name, matched)| (name.to_string(), matched.declaration))
        .collect()
}

pub(crate) fn resolve_cascaded_properties_base<'a>(
    doc: &Document,
    node_id: NodeId,
    collection: &'a StyleCollection,
    inline_declarations: Option<&'a [Declaration]>,
) -> HashMap<String, &'a Declaration> {
    let mut candidates = Vec::new();
    collection.candidate_selectors(doc, node_id, &mut candidates);
    owned_declarations(resolve_base_cascaded_properties(
        doc,
        node_id,
        collection,
        inline_declarations,
        &candidates,
    ))
}

pub fn resolve_document_styles_with_media_and_state(
    doc: &Document,
    author_css: Option<&str>,
    media: MediaContext,
    state: &crate::StateContext,
) -> HashMap<NodeId, crate::properties::ComputedStyle> {
    crate::state::with_state(*state, || {
        resolve_document_styles_with_media(doc, author_css, media)
    })
}
