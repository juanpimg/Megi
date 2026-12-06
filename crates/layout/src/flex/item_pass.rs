//! First layout pass of the flex algorithm: each item is laid out with its
//! resolved main size fixed, and its cross size is measured (or taken from an
//! explicit `height`/`width`).
//!
//! CSS Flexible Box Layout Module Level 1 §9.4 step 4: the cross size of an item
//! that is not stretched is its hypothetical cross size — the fit-content size on
//! an `auto` axis (CSS 2.2 §10.3.5), never the whole container. Resolving a cyclic
//! `width: 100%` against the container here made Vector 2022's tab wrappers
//! (#1013) as wide as the page.

use super::*;

use super::helpers::{
    clamp_main, edges_main, explicit_cross, first_line_baseline, resolve_align_self,
};

pub(super) fn set_cross(child: &mut LayoutBox, row: bool, value: f32) {
    if row {
        child.dimensions.content.height = value.max(0.0);
    } else {
        child.dimensions.content.width = value.max(0.0);
    }
}

/// Container geometry shared by every item of the first layout pass.
#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub(super) origin_x: f32,
    pub(super) origin_y: f32,
    pub(super) row: bool,
    pub(super) definite_height: Option<f32>,
    pub(super) container_width: f32,
    pub(super) container_align: AlignItems,
}

/// Lays out one flex item at a provisional origin (the container's content box
/// origin) with its main size fixed; the cross size is measured from its content.
pub(super) fn layout_item_at(
    item: &mut Item<'_>,
    frame: Frame,
    measurer: &dyn TextMeasurer,
    memo: &IntrinsicMemo,
) {
    let Frame {
        origin_x,
        origin_y,
        row,
        definite_height,
        container_width,
        container_align,
    } = frame;
    let edges = item.edges;
    let (content_width, content_height) = if row {
        (item.used_main.max(0.0), 0.0)
    } else {
        let cross_edges = edges.margin.left
            + edges.margin.right
            + edges.padding.left
            + edges.padding.right
            + edges.border.left
            + edges.border.right;
        let available = (container_width - cross_edges).max(0.0);
        let cross = explicit_cross(
            &item.style,
            false,
            definite_height,
            container_width,
            edges_main(&edges, true),
        )
        .unwrap_or_else(|| {
            if resolve_align_self(&item.style, container_align) == AlignSelf::Stretch {
                available
            } else {
                // CSS Flexbox 1 §9.4 step 4: an item that is not stretched uses its
                // hypothetical cross size. For `width: auto` that is the fit-content
                // size, i.e. min(max-content, available) (CSS 2.2 §10.3.5) — not the
                // whole container width. Vector 2022's `width: 100%` column wrappers
                // (#1013) would otherwise measure against the full column.
                crate::block::shrink_to_fit_content_width(
                    item.child,
                    available,
                    container_width,
                    measurer,
                    memo,
                )
            }
        });
        (cross.max(0.0), item.used_main.max(0.0))
    };
    let child = &mut *item.child;
    child.dimensions.content.x = origin_x + edges.border.left + edges.padding.left;
    child.dimensions.content.y = origin_y + edges.border.top + edges.padding.top;
    child.dimensions.content.width = content_width;
    child.dimensions.content.height = content_height;
    child.dimensions.margin = edges.margin;
    child.dimensions.padding = edges.padding;
    child.dimensions.border = edges.border;
    let mut pos = crate::block::PositioningContext::from_containing_block(
        Rect::new(origin_x, origin_y, content_width, content_height),
        memo,
    );
    // CSS Flexbox 1 §4.5: the automatic minimum size keeps a flex item at its
    // min-content width when that fits the line. Arbitrary word breaking is a
    // last resort for content forced below that minimum (CSS Text 3 §4), so
    // short labels such as "Web"/"CSS"/"Theme" stay whole. A genuinely long
    // word that had to be capped by the available space still wraps.
    pos.wrap_long_words = !matches!(item.style.white_space, WhiteSpace::Nowrap | WhiteSpace::Pre)
        && item.min_content_main > item.used_main + 0.001;
    layout_box_contents(child, definite_height, false, measurer, pos);
    if row {
        item.used_cross = explicit_cross(
            &item.style,
            true,
            definite_height,
            container_width,
            edges_main(&edges, false),
        )
        .unwrap_or(child.dimensions.content.height);
        child.dimensions.content.height = item.used_cross.max(0.0);
    } else {
        item.used_cross = child.dimensions.content.width;
        let auto_column_height = matches!(item.style.flex_basis, Length::Auto)
            && matches!(item.style.height, Length::Auto)
            && item.style.calc_lengths.height.is_none()
            && (definite_height.is_none() || item.flex_grow == 0.0);
        if auto_column_height {
            item.used_main = clamp_main(
                &item.style,
                child.dimensions.content.height,
                false,
                container_width,
                edges_main(&edges, false),
            );
        }
        // `layout_box_contents` recomputed the item's height from its content; when the
        // column main size is definite or flexed, it is authoritative.
        child.dimensions.content.height = item.used_main.max(0.0);
    }
    item.baseline_from_margin_top = first_line_baseline(child).map(|baseline| {
        baseline
            - (child.dimensions.content.y - edges.padding.top - edges.border.top - edges.margin.top)
    });
}
