//! Multi-threaded CSS cascade resolution over disjoint DOM subtrees (M8).
//!
//! Top-level ancestor elements are resolved sequentially up to a shallow BFS
//! frontier carrying enough independent subtrees for the worker pool; each worker
//! resolves its assigned subtrees with thread-local caches and scopes, yielding
//! identical [`ComputedStyle`] and [`PseudoStyles`] maps with zero shared locks.

use super::document::{
    StyleResolutionScratch, StyleResolveCtx, resolve_document_styles_from_collection_inner,
    resolve_single_element,
};
use super::*;

/// Upper bound on worker threads spawned for a single parallel style pass.
pub const DEFAULT_MAX_PARALLEL_WORKERS: usize = 8;

/// Minimum DOM arena size before spawning worker threads pays back spawn cost.
const MIN_PARALLEL_DOC_NODES: usize = 512;

/// Maximum top-down BFS depth explored when searching for a wide subtree frontier.
const MAX_FRONTIER_DEPTH: usize = 6;

/// Returns the default worker count clamped to `1..=DEFAULT_MAX_PARALLEL_WORKERS`.
pub fn default_parallel_threads() -> usize {
    std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1)
        .clamp(1, DEFAULT_MAX_PARALLEL_WORKERS)
}

/// Resolves computed and pseudo-element styles across up to `threads` workers.
pub fn resolve_document_styles_from_collection_parallel(
    doc: &Document,
    collection: &StyleCollection,
    threads: usize,
) -> (
    HashMap<NodeId, crate::properties::ComputedStyle>,
    PseudoStyles,
) {
    resolve_document_styles_from_collection_parallel_inner(doc, collection, true, threads)
}

/// Resolves computed styles with an explicit [`MediaContext`] across up to `threads` workers.
pub fn resolve_document_styles_with_media_parallel(
    doc: &Document,
    author_css: Option<&str>,
    media: MediaContext,
    threads: usize,
) -> HashMap<NodeId, crate::properties::ComputedStyle> {
    let mut collection = crate::user_agent::create_user_agent_style_collection();
    collection.media = media;
    if let Some(css) = author_css {
        collection.add_css(css, Origin::Author);
    }
    resolve_document_styles_from_collection_parallel_inner(doc, &collection, false, threads).0
}

fn collect_direct_children(doc: &Document, parent: NodeId, out: &mut Vec<NodeId>) {
    let mut child = doc.node(parent).first_child;
    while let Some(id) = child {
        out.push(id);
        child = doc.node(id).next_sibling;
    }
}

fn resolve_subtree(
    ctx: StyleResolveCtx<'_>,
    subtree_root: NodeId,
    scratch: &mut StyleResolutionScratch,
    stack: &mut Vec<NodeId>,
) {
    stack.clear();
    stack.push(subtree_root);
    while let Some(node_id) = stack.pop() {
        resolve_single_element(ctx, node_id, scratch);
        let mut child = ctx.doc.node(node_id).last_child;
        while let Some(c) = child {
            stack.push(c);
            child = ctx.doc.node(c).prev_sibling;
        }
    }
}

pub(crate) fn resolve_document_styles_from_collection_parallel_inner(
    doc: &Document,
    collection: &StyleCollection,
    include_pseudos: bool,
    threads: usize,
) -> (
    HashMap<NodeId, crate::properties::ComputedStyle>,
    PseudoStyles,
) {
    let workers = threads.clamp(1, DEFAULT_MAX_PARALLEL_WORKERS);
    if workers <= 1 || doc.len() < MIN_PARALLEL_DOC_NODES {
        return resolve_document_styles_from_collection_inner(doc, collection, include_pseudos);
    }

    let _sibling_scope = crate::selector::document_scope();
    let check_pseudos = include_pseudos && collection.may_have_pseudo_rules();
    let root_element = document_element_id(doc);
    let mut prefix = StyleResolutionScratch::new();
    let prefix_ctx = StyleResolveCtx {
        doc,
        collection,
        check_pseudos,
        root_element,
        shared_styles: None,
        shared_keys: None,
        use_style_cache: true,
    };

    // Expand level-by-level until we find a wide frontier of independent subtrees.
    let target_frontier = workers.saturating_mul(2);
    let mut level = Vec::new();
    collect_direct_children(doc, doc.root(), &mut level);

    for _depth in 0..MAX_FRONTIER_DEPTH {
        let element_count = level
            .iter()
            .filter(|&&id| doc.node(id).as_element().is_some())
            .count();
        if element_count >= target_frontier || level.is_empty() {
            break;
        }
        let mut next_level = Vec::new();
        for node_id in level {
            resolve_single_element(prefix_ctx, node_id, &mut prefix);
            collect_direct_children(doc, node_id, &mut next_level);
        }
        level = next_level;
    }

    if level.len() < 2 {
        let mut stack = level;
        while let Some(node_id) = stack.pop() {
            resolve_single_element(prefix_ctx, node_id, &mut prefix);
            let mut child = doc.node(node_id).last_child;
            while let Some(c) = child {
                stack.push(c);
                child = doc.node(c).prev_sibling;
            }
        }
        return (prefix.styles, prefix.pseudo_styles);
    }

    let active_workers = workers.min(level.len());
    let mut buckets: Vec<Vec<NodeId>> = vec![Vec::new(); active_workers];
    for (idx, node_id) in level.into_iter().enumerate() {
        buckets[idx % active_workers].push(node_id);
    }

    let calc_viewport = crate::calc::viewport();
    let state_ctx = crate::state::current();
    let in_pass_scope = crate::selector::MATCH_PASS_DEPTH.with(|depth| depth.get() > 0);
    let worker_ctx = StyleResolveCtx {
        doc,
        collection,
        check_pseudos,
        root_element,
        shared_styles: Some(&prefix.styles),
        shared_keys: Some(&prefix.style_keys),
        use_style_cache: true,
    };

    let worker_results: Vec<(
        HashMap<NodeId, crate::properties::ComputedStyle>,
        PseudoStyles,
    )> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(active_workers);
        for bucket in &buckets {
            handles.push(scope.spawn(move || {
                crate::calc::with_viewport(calc_viewport.0, calc_viewport.1, || {
                    crate::state::with_state(state_ctx, || {
                        let _sib = crate::selector::document_scope();
                        let _pass = in_pass_scope.then(crate::selector::style_pass_scope);
                        let mut scratch = StyleResolutionScratch::new();
                        let mut stack = Vec::new();
                        for &subtree_root in bucket {
                            resolve_subtree(worker_ctx, subtree_root, &mut scratch, &mut stack);
                        }
                        (scratch.styles, scratch.pseudo_styles)
                    })
                })
            }));
        }
        handles
            .into_iter()
            .map(|handle| handle.join().expect("css parallel worker panicked"))
            .collect()
    });

    let total_styles: usize = prefix.styles.len()
        + worker_results
            .iter()
            .map(|(styles, _)| styles.len())
            .sum::<usize>();
    let total_pseudos: usize = prefix.pseudo_styles.len()
        + worker_results
            .iter()
            .map(|(_, pseudos)| pseudos.len())
            .sum::<usize>();

    let mut styles = HashMap::with_capacity(total_styles);
    styles.extend(prefix.styles);
    let mut pseudo_styles = HashMap::with_capacity(total_pseudos);
    pseudo_styles.extend(prefix.pseudo_styles);
    for (local_styles, local_pseudos) in worker_results {
        styles.extend(local_styles);
        pseudo_styles.extend(local_pseudos);
    }

    (styles, pseudo_styles)
}
