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
///
/// Tables put their independent rows under `html > body > … > table > tbody > tr`,
/// often deeper than the old six-level limit, so a page that is one big table fell
/// back to a sequential cascade. Sixteen levels still resolves only the narrow
/// ancestor spine before splitting at the first level with enough siblings.
const MAX_FRONTIER_DEPTH: usize = 16;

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
    let trace = std::env::var_os("MEGI_TRACE_PHASES").is_some();
    if trace {
        eprintln!(
            "css parallel: requested={threads} workers={workers} nodes={}",
            doc.len()
        );
    }
    if workers <= 1 || doc.len() < MIN_PARALLEL_DOC_NODES {
        if trace {
            eprintln!("css parallel: sequential fallback");
        }
        return resolve_document_styles_from_collection_inner(doc, collection, include_pseudos);
    }

    let _sibling_scope = crate::selector::document_scope();
    crate::cascade::profile::start();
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

    // Expand the largest frontier subtree until the remaining subtrees are balanced
    // enough for the workers. A plain depth threshold stopped at the fifteen body
    // children and sent a 1,608-row table to one worker; size-aware splitting reaches
    // the table rows instead.
    let target_frontier = workers;
    let mut frontier: Vec<(NodeId, usize)> = Vec::new();
    let mut roots = Vec::new();
    collect_direct_children(doc, doc.root(), &mut roots);
    for node_id in roots {
        frontier.push((node_id, doc.subtree_size(node_id)));
    }
    let mut frontier_nodes: usize = frontier.iter().map(|(_, size)| *size).sum();

    for depth in 0..MAX_FRONTIER_DEPTH {
        if frontier.is_empty() {
            break;
        }
        let element_count = frontier
            .iter()
            .filter(|(id, _)| doc.node(*id).as_element().is_some())
            .count();
        let largest = frontier.iter().map(|(_, size)| *size).max().unwrap_or(0);
        let total = frontier_nodes.max(1);
        // No subtree may exceed ~75% of the frontier work for two workers; the
        // integer form keeps the comparison deterministic.
        let balanced = largest.saturating_mul(workers).saturating_mul(2) <= total.saturating_mul(3);
        if trace {
            eprintln!(
                "css parallel: depth={depth} level={} elements={element_count} largest={largest} total={total} balanced={balanced}",
                frontier.len()
            );
        }
        if element_count >= target_frontier && balanced {
            break;
        }
        let (index, _) = frontier
            .iter()
            .enumerate()
            .max_by_key(|(_, (_, size))| *size)
            .expect("non-empty frontier");
        let (node_id, size) = frontier.remove(index);
        frontier_nodes = frontier_nodes.saturating_sub(size);
        if doc.node(node_id).as_element().is_some() {
            resolve_single_element(prefix_ctx, node_id, &mut prefix);
        }
        let mut children = Vec::new();
        collect_direct_children(doc, node_id, &mut children);
        for child in children {
            let size = doc.subtree_size(child);
            frontier_nodes = frontier_nodes.saturating_add(size);
            frontier.push((child, size));
        }
    }

    if frontier.is_empty() {
        return (prefix.styles, prefix.pseudo_styles);
    }
    if frontier.len() < 2 {
        let mut stack: Vec<NodeId> = frontier.into_iter().map(|(id, _)| id).collect();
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

    let active_workers = workers.min(frontier.len());
    // Greedy size-balanced buckets (deterministic: size desc, then NodeId).
    frontier.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.get().cmp(&a.0.get())));
    let mut buckets: Vec<Vec<NodeId>> = vec![Vec::new(); active_workers];
    let mut loads = vec![0usize; active_workers];
    for (node_id, size) in frontier {
        let worker = loads
            .iter()
            .enumerate()
            .min_by_key(|(index, load)| (**load, *index))
            .map(|(index, _)| index)
            .unwrap_or(0);
        loads[worker] = loads[worker].saturating_add(size);
        buckets[worker].push(node_id);
    }
    if trace {
        eprintln!(
            "css parallel: split buckets={:?}",
            buckets.iter().map(Vec::len).collect::<Vec<_>>()
        );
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
    crate::cascade::profile::report("parallel");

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
