//! Flex line grouping (CSS Flexible Box Layout 1 §9.3 step 5).

use super::*;

/// Groups the items into flex lines, wrapping when `wrap_enabled` and the main size is
/// definite; records each item's line index for the later passes.
pub(super) fn group_into_lines(
    items: &mut [Item<'_>],
    container_main: Option<f32>,
    main_gap: f32,
    wrap_enabled: bool,
    row: bool,
) -> Vec<Vec<usize>> {
    let mut lines: Vec<Vec<usize>> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    let mut current_main = 0.0_f32;
    let outer_mains: Vec<f32> = items.iter().map(|item| item.outer_main(row)).collect();
    for (index, item_outer) in outer_mains.iter().enumerate() {
        let item_outer = *item_outer;
        let needed = if current.is_empty() {
            item_outer
        } else {
            current_main + main_gap + item_outer
        };
        if wrap_enabled
            && let Some(limit) = container_main
            && !current.is_empty()
            && needed > limit + 0.001
        {
            lines.push(std::mem::take(&mut current));
            current_main = item_outer;
        } else {
            current_main = needed;
        }
        current.push(index);
        items[index].line = lines.len();
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Total main size of a column-reverse container with automatic height.
pub(super) fn column_reverse_total(items: &[Item<'_>], main_gap: f32) -> f32 {
    items.iter().map(|item| item.outer_main(false)).sum::<f32>()
        + main_gap * (items.len().saturating_sub(1) as f32)
}

/// Applies the cross-axis min/max constraints to a stretched item's used cross size.
pub(super) fn clamp_cross(
    style: &ComputedStyle,
    mut target: f32,
    cross_size: f32,
    row: bool,
) -> f32 {
    let (min, max) = if row {
        (style.min_height, style.max_height)
    } else {
        (style.min_width, style.max_width)
    };
    let (min_calc, max_calc) = if row {
        (style.calc_lengths.min_height, style.calc_lengths.max_height)
    } else {
        (style.calc_lengths.min_width, style.calc_lengths.max_width)
    };
    if let Some(min) = crate::calc::length_optional(min, min_calc, Some(cross_size)) {
        target = target.max(min);
    }
    if let Some(max) = crate::calc::length_optional(max, max_calc, Some(cross_size)) {
        target = target.min(max.max(0.0));
    }
    target
}
