//! Sized submodule of the parent facade (verbatim move).

#[allow(unused_imports)]
use super::*;

/// Per-thread scratch buffers and style caches for cascade resolution.
pub(crate) struct StyleResolutionScratch {
    pub(crate) styles: HashMap<NodeId, crate::properties::ComputedStyle>,
    pub(crate) pseudo_styles: PseudoStyles,
    pub(crate) style_cache: HashMap<u128, crate::properties::ComputedStyle, FastBuildHasher>,
    pub(crate) style_seen: HashMap<u128, u8, FastBuildHasher>,
    pub(crate) style_keys: HashMap<NodeId, u128, FastBuildHasher>,
    pub(crate) candidates: Vec<Candidate>,
    /// Candidates that may style `::before`/`::after` on the element being resolved.
    pub(crate) pseudo_candidates: Vec<Candidate>,
}

impl StyleResolutionScratch {
    pub(crate) fn new() -> Self {
        Self {
            styles: HashMap::new(),
            pseudo_styles: HashMap::new(),
            style_cache: HashMap::with_hasher(FastBuildHasher),
            style_seen: HashMap::with_hasher(FastBuildHasher),
            style_keys: HashMap::with_hasher(FastBuildHasher),
            candidates: Vec::new(),
            pseudo_candidates: Vec::new(),
        }
    }
}

/// Shared read-only context passed into element cascade resolution.
#[derive(Clone, Copy)]
pub(crate) struct StyleResolveCtx<'a> {
    pub(crate) doc: &'a Document,
    pub(crate) collection: &'a StyleCollection,
    pub(crate) check_pseudos: bool,
    pub(crate) root_element: Option<NodeId>,
    pub(crate) shared_styles: Option<&'a HashMap<NodeId, crate::properties::ComputedStyle>>,
    pub(crate) shared_keys: Option<&'a HashMap<NodeId, u128, FastBuildHasher>>,
    /// Whether this pass may reuse [`StyleResolutionScratch::style_cache`].
    ///
    /// A full document pass resolves every element top-down, so equal declaration
    /// sets always share inheritance context. An incremental restyle only resolves
    /// dirty subtrees: their parent styles may already be the *new* ones while the
    /// cache was filled from the previous pass, so equal keys could alias styles
    /// computed against different ancestors. Restyle disables the cache.
    pub(crate) use_style_cache: bool,
}

/// Resolves one DOM element into `scratch`, optionally falling back to an immutable
/// ancestor prefix (`shared_styles`, `shared_keys`) when running inside a parallel worker.
pub(crate) fn resolve_single_element(
    ctx: StyleResolveCtx<'_>,
    node_id: NodeId,
    scratch: &mut StyleResolutionScratch,
) {
    let StyleResolveCtx {
        doc,
        collection,
        check_pseudos,
        root_element,
        shared_styles,
        shared_keys,
        use_style_cache,
    } = ctx;
    let Some(el) = doc.node(node_id).as_element() else {
        return;
    };
    let inline_decls = el.get_attribute("style").map(parse_inline_style);
    let hints = presentational_declarations(doc, node_id);

    collection.candidate_selectors(doc, node_id, &mut scratch.candidates);
    let mut best = resolve_base_cascaded_properties_for(
        doc,
        node_id,
        None,
        collection,
        inline_decls.as_deref(),
        Some(&hints),
        &scratch.candidates,
    );
    merge_container_rules_for(doc, node_id, None, collection, &mut best);
    apply_revert_for(
        doc,
        node_id,
        None,
        collection,
        &scratch.candidates,
        &mut best,
    );
    apply_revert_layer_for(
        doc,
        node_id,
        None,
        collection,
        &scratch.candidates,
        &mut best,
    );
    let max_width_from_ua = cascaded_from_ua(&best, "max-width");
    let cascaded = owned_declarations(best);

    let parent_id = doc.node(node_id).parent;
    let parent_style = parent_id.and_then(|p| {
        scratch
            .styles
            .get(&p)
            .or_else(|| shared_styles.and_then(|s| s.get(&p)))
    });
    let root_style = root_element.and_then(|element| {
        scratch
            .styles
            .get(&element)
            .or_else(|| shared_styles.and_then(|s| s.get(&element)))
    });
    // Inline `style="..."` and presentational-hint declarations live in a
    // per-element buffer whose memory could be reused by the next element, so
    // they are excluded from the cache (both are rare); everything else lives
    // in the immutable StyleCollection, where declaration addresses are stable.
    let is_modal = crate::state::is_modal(doc, node_id);
    let cacheable = use_style_cache && inline_decls.is_none() && hints.is_empty() && !is_modal;
    let parent_key = if use_style_cache {
        parent_id
            .and_then(|parent| {
                scratch
                    .style_keys
                    .get(&parent)
                    .copied()
                    .or_else(|| shared_keys.and_then(|k| k.get(&parent).copied()))
            })
            .unwrap_or(0x9e37_79b9_7f4a_7c15)
    } else {
        0
    };
    let cache_key = if use_style_cache {
        style_cache_key(parent_key, &cascaded, max_width_from_ua)
    } else {
        0
    };
    if cacheable && let Some(cached) = scratch.style_cache.get(&cache_key) {
        scratch.styles.insert(node_id, cached.clone());
        scratch.style_keys.insert(node_id, cache_key);
    } else {
        let mut computed =
            crate::properties::ComputedStyle::compute(&cascaded, parent_style, root_style);
        computed.max_width_from_ua = max_width_from_ua;
        if is_modal {
            computed.set_backdrop_color(resolve_backdrop_color(
                doc,
                node_id,
                collection,
                parent_style,
                root_style,
            ));
        }
        if cacheable {
            // Only repeated declaration sets are cached; unique elements pay a
            // cheap hash/counter instead of a full ComputedStyle clone, and the
            // miss path never clones (the computed value moves into `styles`).
            let seen = scratch.style_seen.entry(cache_key).or_insert(0);
            *seen = seen.saturating_add(1);
            if *seen >= 2 && scratch.style_cache.len() < 1024 {
                scratch.style_cache.insert(cache_key, computed.clone());
            }
        }
        scratch.styles.insert(node_id, computed);
        if cacheable {
            scratch.style_keys.insert(node_id, cache_key);
        } else if use_style_cache {
            let mut hash = 0xcbf2_9ce4_8422_2325u64;
            for &byte in node_id.get().to_le_bytes().iter() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x100_0000_01b3);
            }
            scratch
                .style_keys
                .insert(node_id, u128::from(hash) << 64 | u128::from(hash ^ 0xa5a5));
        }
    }

    if check_pseudos {
        let originating_style = scratch.styles.get(&node_id);
        let pseudo_root_style = root_element.and_then(|element| {
            scratch
                .styles
                .get(&element)
                .or_else(|| shared_styles.and_then(|s| s.get(&element)))
        });
        collection.pseudo_candidate_selectors(doc, node_id, &mut scratch.pseudo_candidates);
        for pseudo in [PseudoElement::Before, PseudoElement::After] {
            let pseudo_cascaded = resolve_pseudo_cascaded_with_candidates(
                doc,
                node_id,
                pseudo,
                collection,
                &scratch.pseudo_candidates,
            );
            if pseudo_cascaded.is_empty() {
                continue;
            }
            let computed_pseudo = crate::properties::ComputedStyle::compute(
                &pseudo_cascaded,
                originating_style,
                pseudo_root_style,
            );
            if computed_pseudo.content.generates_box() {
                scratch
                    .pseudo_styles
                    .insert((node_id, pseudo), computed_pseudo);
            }
        }
    }
}

pub(crate) fn resolve_document_styles_from_collection_inner(
    doc: &Document,
    collection: &StyleCollection,
    include_pseudos: bool,
) -> (
    HashMap<NodeId, crate::properties::ComputedStyle>,
    PseudoStyles,
) {
    resolve_document_styles_from_collection_inner_with_cache(doc, collection, include_pseudos, true)
}

/// [`resolve_document_styles_from_collection_inner`] with an explicit style-cache switch.
///
/// Incremental restyle passes turn the cache off: they only resolve dirty subtrees, so the
/// per-pass cache would mix entries computed against different inheritance contexts.
pub(crate) fn resolve_document_styles_from_collection_inner_with_cache(
    doc: &Document,
    collection: &StyleCollection,
    include_pseudos: bool,
    use_style_cache: bool,
) -> (
    HashMap<NodeId, crate::properties::ComputedStyle>,
    PseudoStyles,
) {
    // One sibling-index cache for the whole pass: `:nth-*` matching becomes O(1) per element
    // instead of scanning the sibling chain.
    let _sibling_scope = crate::selector::document_scope();

    let mut scratch = StyleResolutionScratch::new();
    let check_pseudos = include_pseudos && collection.may_have_pseudo_rules();
    let root = doc.root();
    // `rem` resolves against the document element, not the Document node (#rem-root).
    let root_element = document_element_id(doc);

    // Collect elements in top-down pre-order traversal
    let mut stack = Vec::new();
    let mut curr = doc.node(root).first_child;
    while let Some(child_id) = curr {
        stack.push(child_id);
        curr = doc.node(child_id).next_sibling;
    }

    let ctx = StyleResolveCtx {
        doc,
        collection,
        check_pseudos,
        root_element,
        shared_styles: None,
        shared_keys: None,
        use_style_cache,
    };
    while let Some(node_id) = stack.pop() {
        resolve_single_element(ctx, node_id, &mut scratch);

        // Push children in reverse order (last child first) so the first child is popped
        // first; this avoids a temporary allocation per node on the hot resolution path.
        let mut child = doc.node(node_id).last_child;
        while let Some(c) = child {
            stack.push(c);
            child = doc.node(c).prev_sibling;
        }
    }

    (scratch.styles, scratch.pseudo_styles)
}
