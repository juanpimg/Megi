//! Parallel box-tree construction across wide sibling containers (M8).
//!
//! Leaf module over `box_for_node`, `cache`, and `fixups` (no cycle).

use super::fixups::normalize_block_children;
use super::*;

const MIN_PARALLEL_CHILDREN: usize = 16;
const MAX_PARALLEL_WORKERS: usize = 8;

/// Collects direct child IDs of `node_id`, flattening `display: contents` like sequential build.
fn collect_flattened_children(
    doc: &Document,
    node_id: NodeId,
    styles: &HashMap<NodeId, ComputedStyle>,
) -> Vec<NodeId> {
    let mut ids = Vec::new();
    let mut curr = doc.node(node_id).first_child;
    while let Some(child_id) = curr {
        let child_node = doc.node(child_id);
        let is_contents = styles
            .get(&child_id)
            .is_some_and(|s| s.display == Display::Contents);
        if is_contents {
            let mut grandchild = child_node.first_child;
            while let Some(gc_id) = grandchild {
                ids.push(gc_id);
                grandchild = doc.node(gc_id).next_sibling;
            }
        } else {
            ids.push(child_id);
        }
        curr = child_node.next_sibling;
    }
    ids
}

/// Shared read-only context passed into parallel tree building workers.
#[derive(Clone, Copy)]
struct TreeBuildCtx<'a> {
    doc: &'a Document,
    styles: &'a HashMap<NodeId, ComputedStyle>,
    replaced_sizes: Option<&'a HashMap<NodeId, (f32, f32)>>,
}

/// Splits `child_ids` across worker threads, building subtrees sequentially per worker.
fn build_children_parallel(
    ctx: TreeBuildCtx<'_>,
    child_ids: &[NodeId],
    inherited_style: Option<&Arc<ComputedStyle>>,
    depth: usize,
    threads: usize,
) -> (Vec<LayoutBox>, bool) {
    let workers = threads.clamp(1, MAX_PARALLEL_WORKERS).min(child_ids.len());
    if workers <= 1 || child_ids.len() < MIN_PARALLEL_CHILDREN {
        let mut style_cache = StyleCache::default();
        let mut counters = CounterScope::default();
        let mut clip = false;
        let mut out = Vec::with_capacity(child_ids.len());
        for &cid in child_ids {
            if let Some(boxed) = build_box_for_node(
                ctx.doc,
                cid,
                ctx.styles,
                None,
                inherited_style,
                ctx.replaced_sizes,
                &mut clip,
                &mut style_cache,
                &mut counters,
                depth,
            ) {
                out.push(boxed);
            }
        }
        return (out, clip);
    }

    let chunk_len = child_ids.len().div_ceil(workers);
    let results: Vec<(Vec<LayoutBox>, bool)> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for slice in child_ids.chunks(chunk_len) {
            handles.push(scope.spawn(move || {
                let mut style_cache = StyleCache::default();
                let mut counters = CounterScope::default();
                let mut clip = false;
                let mut out = Vec::with_capacity(slice.len());
                for &cid in slice {
                    if let Some(boxed) = build_box_for_node(
                        ctx.doc,
                        cid,
                        ctx.styles,
                        None,
                        inherited_style,
                        ctx.replaced_sizes,
                        &mut clip,
                        &mut style_cache,
                        &mut counters,
                        depth,
                    ) {
                        out.push(boxed);
                    }
                }
                (out, clip)
            }));
        }
        handles
            .into_iter()
            .map(|h| h.join().expect("tree builder worker panicked"))
            .collect()
    });

    let total: usize = results.iter().map(|(v, _)| v.len()).sum();
    let mut out = Vec::with_capacity(total);
    let mut has_clip = false;
    for (v, c) in results {
        out.extend(v);
        has_clip |= c;
    }
    (out, has_clip)
}

/// Descends through thin outer containers (`<html>`, `<body>`) and fans out the first
/// wide normal block container whose direct child count is at least `MIN_PARALLEL_CHILDREN`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_layout_tree_internal_parallel(
    doc: &Document,
    styles: &HashMap<NodeId, ComputedStyle>,
    pseudo_styles: Option<&PseudoStyles>,
    replaced_sizes: Option<&HashMap<NodeId, (f32, f32)>>,
    threads: usize,
) -> Option<(LayoutBox, bool)> {
    let workers = threads.clamp(1, MAX_PARALLEL_WORKERS);
    if workers <= 1 || pseudo_styles.is_some() {
        return build_layout_tree_internal(doc, styles, pseudo_styles, replaced_sizes);
    }
    // Locate root element then build normally if the wide container has already fewer children,
    // or use a shallow recursive parallel wrapper for wide plain block containers.
    let mut root_el_id = None;
    let mut curr = doc.node(doc.root()).first_child;
    while let Some(child_id) = curr {
        if doc.node(child_id).as_element().is_some() {
            root_el_id = Some(child_id);
            break;
        }
        curr = doc.node(child_id).next_sibling;
    }
    let root_node_id = root_el_id?;
    let mut has_overflow_clip = false;
    let mut style_cache = StyleCache::default();
    let mut counters = CounterScope::default();
    let boxed = build_wide_or_seq(
        doc,
        root_node_id,
        styles,
        None,
        replaced_sizes,
        &mut has_overflow_clip,
        &mut style_cache,
        &mut counters,
        0,
        workers,
    )?;
    Some((boxed, has_overflow_clip))
}

#[allow(clippy::too_many_arguments)]
fn build_wide_or_seq(
    doc: &Document,
    node_id: NodeId,
    styles: &HashMap<NodeId, ComputedStyle>,
    inherited_style: Option<&Arc<ComputedStyle>>,
    replaced_sizes: Option<&HashMap<NodeId, (f32, f32)>>,
    has_overflow_clip: &mut bool,
    style_cache: &mut StyleCache,
    counters: &mut CounterScope,
    depth: usize,
    workers: usize,
) -> Option<LayoutBox> {
    if depth >= MAX_TREE_BUILD_DEPTH {
        return None;
    }
    // Only descend sequentially through single/few-child block containers (`html`, `body`)
    // until we hit a wide block container or fall back cleanly to `build_box_for_node`.
    if depth <= 6
        && let Some(style) = styles.get(&node_id)
        && style.display == Display::Block
        && style.float == Float::None
        && !matches!(style.position, Position::Absolute | Position::Fixed)
    {
        let child_ids = collect_flattened_children(doc, node_id, styles);
        if child_ids.len() >= MIN_PARALLEL_CHILDREN {
            let own_style = style_cache.intern(style);
            let child_style = style_cache.anonymous_for(&own_style);
            let ctx = TreeBuildCtx {
                doc,
                styles,
                replaced_sizes,
            };
            let (raw_children, children_clip) =
                build_children_parallel(ctx, &child_ids, Some(&child_style), depth + 1, workers);
            *has_overflow_clip |= children_clip;
            let mut has_block = false;
            let mut has_inline = false;
            for child in &raw_children {
                if child.is_block() {
                    has_block = true;
                } else {
                    has_inline = true;
                }
                if has_block && has_inline {
                    break;
                }
            }
            let children =
                normalize_block_children(raw_children, Some(&child_style), has_block && has_inline);
            let mut layout_box =
                LayoutBox::with_shared_style(BoxType::BlockNode(node_id), Some(own_style));
            layout_box.position = style.position;
            layout_box.z_index = if style.position == Position::Static {
                0
            } else {
                style.z_index.unwrap_or(0)
            };
            layout_box.opacity = style.opacity;
            layout_box.children = children;
            layout_box.establishes_stacking_context = style.opacity.is_nan()
                || style.opacity < 1.0
                || (style.position != Position::Static && style.z_index.is_some());
            if !matches!(style.overflow, Overflow::Visible) {
                *has_overflow_clip = true;
            }
            return Some(layout_box);
        }
        // Shallow wrapper with few children (e.g. <html>, <body>): check if a child is wide.
        if child_ids.len() <= 4
            && child_ids
                .iter()
                .any(|&cid| doc.node(cid).as_element().is_some())
        {
            let own_style = style_cache.intern(style);
            let child_style = style_cache.anonymous_for(&own_style);
            let mut raw_children = Vec::with_capacity(child_ids.len());
            for &cid in &child_ids {
                if let Some(child_box) = build_wide_or_seq(
                    doc,
                    cid,
                    styles,
                    Some(&child_style),
                    replaced_sizes,
                    has_overflow_clip,
                    style_cache,
                    counters,
                    depth + 1,
                    workers,
                ) {
                    raw_children.push(child_box);
                }
            }
            let mut has_block = false;
            let mut has_inline = false;
            for child in &raw_children {
                if child.is_block() {
                    has_block = true;
                } else {
                    has_inline = true;
                }
                if has_block && has_inline {
                    break;
                }
            }
            let children =
                normalize_block_children(raw_children, Some(&child_style), has_block && has_inline);
            let mut layout_box =
                LayoutBox::with_shared_style(BoxType::BlockNode(node_id), Some(own_style));
            layout_box.position = style.position;
            layout_box.z_index = if style.position == Position::Static {
                0
            } else {
                style.z_index.unwrap_or(0)
            };
            layout_box.opacity = style.opacity;
            layout_box.children = children;
            layout_box.establishes_stacking_context = style.opacity.is_nan()
                || style.opacity < 1.0
                || (style.position != Position::Static && style.z_index.is_some());
            if !matches!(style.overflow, Overflow::Visible) {
                *has_overflow_clip = true;
            }
            return Some(layout_box);
        }
    }

    build_box_for_node(
        doc,
        node_id,
        styles,
        None,
        inherited_style,
        replaced_sizes,
        has_overflow_clip,
        style_cache,
        counters,
        depth,
    )
}
