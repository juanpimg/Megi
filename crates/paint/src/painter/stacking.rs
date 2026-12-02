use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_stacking_context(
    layout_box: &LayoutBox,
    list: &mut DisplayList,
    skip: PaintSkip,
    resources: &PaintResources<'_>,
    inherited_hidden: bool,
    is_root: bool,
    depth: usize,
    contexts: &HashMap<usize, ContextBuckets<'_>>,
) {
    let start = list.len();
    let hidden = effective_hidden(layout_box, inherited_hidden);
    let opacity = layout_box.opacity.clamp(0.0, 1.0);

    // CSS Transforms 1: emit a PushTransform/PopTransform pair so the rasterizer
    // applies the matrix at paint time (translate/rotate/scale). Layout no longer
    // bakes the transform into the AABB, so the geometry stays in local space.
    let transform_matrix = layout_box.style.as_ref().and_then(|style| {
        let transform = style.transform?;
        let border = layout_box.dimensions.border_box();
        let (ox, oy) = style.transform_origin.resolve(border.width, border.height);
        let transform = transform.resolve(border.width, border.height);
        let effective = transform.around_origin(border.x + ox, border.y + oy);
        Some([
            effective.a,
            effective.b,
            effective.c,
            effective.d,
            effective.e,
            effective.f,
        ])
    });
    if let Some(matrix) = transform_matrix {
        list.push(DisplayItem::PushTransform { matrix });
    }

    if !hidden {
        paint_background_border(layout_box, list, skip, resources, is_root, 1.0);
    }

    let overflow_clip = if hidden {
        None
    } else {
        overflow_rounded_clip(layout_box)
    };
    if let Some((rect, radii)) = overflow_clip {
        push_rounded_group(list, resources, rect, radii);
    }

    let clip = layout_box.clip;
    if let Some(rect) = clip {
        push_clip_item(list, resources, rect);
    }

    if depth >= MAX_STACKING_CONTEXT_DEPTH {
        paint_block_backgrounds(layout_box, list, skip, resources, hidden, 1.0);
        paint_floats(layout_box, list, skip, resources, hidden, 1.0, depth);
        paint_inline_content(
            layout_box,
            list,
            skip,
            resources,
            hidden,
            TextDecoration::NONE,
            1.0,
        );
        if clip.is_some() {
            pop_clip_item(list, resources);
        }
        if overflow_clip.is_some() {
            pop_rounded_group(list, resources);
        }
        if transform_matrix.is_some() {
            list.push(DisplayItem::PopTransform);
        }
        return;
    }

    let empty = ContextBuckets::default();
    let buckets = contexts
        .get(&(layout_box as *const LayoutBox as usize))
        .unwrap_or(&empty);
    let mut negative: Vec<&LayoutBox> = buckets.negative.to_vec();
    let mut positive: Vec<&LayoutBox> = buckets.positive.to_vec();
    negative.sort_by_key(|context| context.z_index);
    positive.sort_by_key(|context| context.z_index);

    if resources.parallel_threads > 1 && negative.len() >= super::parallel::MIN_PARALLEL_PAINT_ITEMS
    {
        super::parallel::run_parallel_paint(&negative, list, resources, |&context, wl, wr| {
            paint_stacking_context(context, wl, skip, wr, hidden, false, depth + 1, contexts);
        });
    } else {
        for &context in &negative {
            paint_stacking_context(
                context,
                list,
                skip,
                resources,
                hidden,
                false,
                depth + 1,
                contexts,
            );
        }
    }

    paint_block_backgrounds(layout_box, list, skip, resources, hidden, 1.0);
    paint_floats(layout_box, list, skip, resources, hidden, 1.0, depth);
    paint_inline_content(
        layout_box,
        list,
        skip,
        resources,
        hidden,
        TextDecoration::NONE,
        1.0,
    );

    if !hidden
        && !matches!(phase(layout_box, resources.effects_present), Phase::InFlow)
        && let Some(node_id) = layout_box.node_id()
        && resources.images.get(&node_id).is_some()
    {
        // CSS Color 4 §3.2: `paint_stacking_context` wraps the entire subtree
        // in one `OpacityGroup` below, so replaced content emits at full local alpha.
        paint_replaced_element(layout_box, node_id, list, resources, 1.0);
    }

    if resources.parallel_threads > 1
        && buckets.zero.len() >= super::parallel::MIN_PARALLEL_PAINT_ITEMS
    {
        super::parallel::run_parallel_paint(&buckets.zero, list, resources, |&context, wl, wr| {
            paint_stacking_context(context, wl, skip, wr, hidden, false, depth + 1, contexts);
        });
    } else {
        for &context in &buckets.zero {
            paint_stacking_context(
                context,
                list,
                skip,
                resources,
                hidden,
                false,
                depth + 1,
                contexts,
            );
        }
    }

    if resources.parallel_threads > 1 && positive.len() >= super::parallel::MIN_PARALLEL_PAINT_ITEMS
    {
        super::parallel::run_parallel_paint(&positive, list, resources, |&context, wl, wr| {
            paint_stacking_context(context, wl, skip, wr, hidden, false, depth + 1, contexts);
        });
    } else {
        for &context in &positive {
            paint_stacking_context(
                context,
                list,
                skip,
                resources,
                hidden,
                false,
                depth + 1,
                contexts,
            );
        }
    }

    if clip.is_some() {
        pop_clip_item(list, resources);
    }
    if overflow_clip.is_some() {
        pop_rounded_group(list, resources);
    }

    if resources.effects_present
        && inline_filtered_solid(layout_box).is_none()
        && let Some(style) = layout_box.style.as_ref()
        && (!style.filter.is_empty() || style.mix_blend_mode != megi_css::MixBlendMode::Normal)
        && list.len() > start
    {
        let filters = style.filter.clone();
        let blend = style.mix_blend_mode;
        let items: Vec<DisplayItem> = list.items.drain(start..).collect();
        let bounds = items_bounds(&items).unwrap_or_else(|| layout_box.dimensions.border_box());
        let padding = effect_padding(&filters);
        let rect = Rect::new(
            bounds.x - padding,
            bounds.y - padding,
            bounds.width + 2.0 * padding,
            bounds.height + 2.0 * padding,
        );
        list.push(DisplayItem::EffectGroup {
            rect,
            filters,
            blend,
            items,
        });
    }

    if transform_matrix.is_some() {
        list.push(DisplayItem::PopTransform);
    }

    if opacity < 1.0 && list.len() > start {
        let items: Vec<DisplayItem> = list.items.drain(start..).collect();
        let rect = items_bounds(&items).unwrap_or_else(|| layout_box.dimensions.border_box());
        list.push(DisplayItem::OpacityGroup {
            rect,
            opacity,
            items,
        });
    }
}

#[derive(Default)]
pub(super) struct ContextBuckets<'a> {
    negative: Vec<&'a LayoutBox>,
    zero: Vec<&'a LayoutBox>,
    positive: Vec<&'a LayoutBox>,
}

pub(super) fn index_stacking_contexts<'a>(
    root: &'a LayoutBox,
    effects_present: bool,
) -> (HashMap<usize, ContextBuckets<'a>>, Vec<&'a LayoutBox>) {
    let mut contexts = HashMap::new();
    let mut top_layer = Vec::new();
    let root_ptr = root as *const LayoutBox as usize;
    contexts.insert(root_ptr, ContextBuckets::default());
    let mut stack: Vec<(&'a LayoutBox, usize, usize)> = root
        .children
        .iter()
        .rev()
        .map(|child| (child, root_ptr, 1))
        .collect();
    while let Some((node, owner, depth)) = stack.pop() {
        let node_phase = phase(node, effects_present);
        let node_ptr = node as *const LayoutBox as usize;
        if node_phase == Phase::TopLayer {
            top_layer.push(node);
            contexts.entry(node_ptr).or_default();
            for child in node.children.iter().rev() {
                stack.push((child, node_ptr, 1));
            }
            continue;
        }
        let bucket = match node_phase {
            Phase::Negative => Some(0),
            Phase::Zero => Some(1),
            Phase::Positive => Some(2),
            Phase::Float | Phase::InFlow | Phase::TopLayer => None,
        };
        if let Some(bucket) = bucket
            && depth < MAX_STACKING_CONTEXT_DEPTH
        {
            contexts.entry(node_ptr).or_default();
            let owner_buckets = contexts.get_mut(&owner).expect("indexed owner context");
            match bucket {
                0 => owner_buckets.negative.push(node),
                1 => owner_buckets.zero.push(node),
                _ => owner_buckets.positive.push(node),
            }
            for child in node.children.iter().rev() {
                stack.push((child, node_ptr, depth + 1));
            }
        } else {
            for child in node.children.iter().rev() {
                stack.push((child, owner, depth));
            }
        }
    }
    (contexts, top_layer)
}
