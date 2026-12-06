//! Content-based automatic minimum size of flex items.
//!
//! CSS Flexbox 1 §4.5: for a row flex item whose `min-width` is `auto` and that
//! is not a scroll container, the automatic minimum size is its min-content
//! contribution (CSS Sizing 3 §5). The contribution is capped by the space left
//! on the line so a genuinely unbreakable word still wraps instead of pushing
//! the line past the viewport.

use super::*;

/// Fills `min_content_main` (uncapped) and `auto_min_main` (capped) for every
/// eligible item in each line.
pub(super) fn resolve_automatic_minimums(
    items: &mut [Item<'_>],
    lines: &[Vec<usize>],
    row: bool,
    container_main: f32,
    gap: f32,
    measurer: &dyn TextMeasurer,
    memo: &IntrinsicMemo,
) {
    if !row {
        return;
    }
    for line in lines {
        for &index in line {
            let item = &items[index];
            let min_width_auto = matches!(item.style.min_width, Length::Auto)
                && item.style.calc_lengths.min_width.is_none();
            let scroll_container = item.style.establishes_bfc();
            if !min_width_auto || scroll_container {
                continue;
            }
            let min_content = crate::block::intrinsic_content_widths(
                items[index].child,
                container_main,
                measurer,
                memo,
            )
            .0
            .max(0.0);
            // CSS Flexbox 1 §4.5: the content-based minimum size is the smaller of
            // the specified size suggestion (a definite `width`) and the content
            // size suggestion (min-content), so a wide item does not inflate its
            // own automatic minimum (#2349).
            let specified = crate::calc::length_optional(
                items[index].style.width,
                items[index].style.calc_lengths.width,
                Some(container_main),
            );
            let min_content = specified.map_or(min_content, |size| min_content.min(size.max(0.0)));
            // CSS Flexbox 1 §4.5 keeps an item at its min-content size and lets the
            // line overflow; only a contribution wider than the whole container is
            // capped, so a single unbreakable word still wraps instead of pushing the
            // line past the viewport (#2349, overflow tests).
            let auto_min = if min_content > container_main {
                let others: f32 = line
                    .iter()
                    .filter(|&&other| other != index)
                    .map(|&other| items[other].outer_main(row))
                    .sum();
                let gaps = gap * (line.len().saturating_sub(1) as f32);
                let cap = (container_main - others - gaps - item.edges_main(row)).max(0.0);
                min_content.min(cap)
            } else {
                min_content
            };
            let item = &mut items[index];
            item.min_content_main = min_content;
            item.auto_min_main = auto_min;
        }
    }
}
