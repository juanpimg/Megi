//! Intrinsic width collection (CSS 2.2 §10.3.5).

use super::*;
use crate::box_tree::{BoxType, LayoutBox};
use crate::inline::TextMeasurer;
use megi_css::{
    BoxSizing, ComputedStyle, Display, FlexDirection, FlexWrap, Length, Position, WhiteSpace,
};

/// Approximate intrinsic content widths: `(preferred minimum, preferred maximum)`.
///
/// Text contributes its widest word as the minimum and its whole (space-collapsed)
/// width as the maximum; inline boxes add their horizontal margins/borders/paddings.
/// Floats/absolutely positioned descendants are ignored.
pub(crate) fn intrinsic_content_widths(
    layout_box: &LayoutBox,
    cb_width: f32,
    measurer: &dyn TextMeasurer,
    memo: &IntrinsicMemo,
) -> (f32, f32) {
    measure_subtree(layout_box, cb_width, measurer, memo)
}

/// Memoized local min/max contribution of one box's subtree.
///
/// The result depends on the subtree and the available width only (the measurer
/// is fixed for a pass), which is exactly the memo's key.
fn measure_subtree(
    layout_box: &LayoutBox,
    cb_width: f32,
    measurer: &dyn TextMeasurer,
    memo: &IntrinsicMemo,
) -> (f32, f32) {
    memo.measure(layout_box, cb_width, || {
        let mut minimum: f32 = 0.0;
        let mut maximum: f32 = 0.0;
        collect_intrinsic_widths(
            layout_box,
            cb_width,
            measurer,
            &mut minimum,
            &mut maximum,
            memo,
        );
        (minimum, maximum)
    })
}
/// The `width` a box contributes to an ancestor's intrinsic width, if it has one.
///
/// CSS Sizing 3 §5.2.1 (cyclic percentages): a percentage whose containing block
/// size depends on the size of the box itself behaves as `auto` while intrinsic
/// sizes are being calculated. [`collect_intrinsic_widths`] measures a whole
/// subtree against one available width, so no percentage here can have a
/// definite basis: resolving it anyway reports the ancestor's line width as this
/// box's contribution. Wikipedia's Vector 2022 tab bar (#1013) is exactly that
/// shape — a `width: 100%` wrapper inside an auto-sized flex item — and every
/// item then claimed the whole bar.
fn intrinsic_width(style: &ComputedStyle) -> Option<f32> {
    if let Some(calc) = style.calc_lengths.width {
        return (calc.percent == 0.0).then(|| crate::calc::sanitize(calc.px));
    }
    match style.width {
        Length::Px(px) => Some(crate::calc::sanitize(px)),
        Length::Percent(_) | Length::Auto => None,
    }
}

/// CSS Text 1 §4.1.1: a collapsible whitespace-only run at the start or end of
/// an inline formatting context is removed. It carries no word separation, so
/// counting it in max-content widths inflates inline wrappers such as
/// `<a>\n  <img>\n</a>`.
fn is_collapsible_whitespace(box_: &LayoutBox) -> bool {
    let BoxType::TextNode(text) = &box_.box_type else {
        return false;
    };
    let preserved = box_
        .style
        .as_ref()
        .is_some_and(|style| matches!(style.white_space, WhiteSpace::Pre | WhiteSpace::PreWrap));
    !preserved && text.chars().all(char::is_whitespace)
}

/// Indices of the first and last children that contribute to intrinsic widths.
fn contributing_child_range(layout_box: &LayoutBox) -> (usize, usize) {
    let children = &layout_box.children;
    let first = children
        .iter()
        .position(|child| !is_collapsible_whitespace(child))
        .unwrap_or(children.len());
    let last = children
        .iter()
        .rposition(|child| !is_collapsible_whitespace(child))
        .unwrap_or(0);
    (first, last)
}

fn collect_intrinsic_widths(
    layout_box: &LayoutBox,
    cb_width: f32,
    measurer: &dyn TextMeasurer,
    minimum: &mut f32,
    maximum: &mut f32,
    memo: &IntrinsicMemo,
) {
    match &layout_box.box_type {
        BoxType::TextNode(text) => {
            // Borrow the parent style when present (the common case): cloning a
            // `ComputedStyle` here costs one heap allocation per measured text node.
            let initial;
            let style = match layout_box.style.as_ref() {
                Some(style) => style,
                None => {
                    initial = ComputedStyle::initial();
                    &initial
                }
            };
            // CSS Text 3 §4.1.1: collapsible white space becomes one space (and
            // disappears at the line edges). Measuring the raw `\n\t\t` string made
            // an inline whitespace node 76 px wide and inflated shrink-to-fit
            // boxes: Wikipedia's 22-px TOC toggle grew to 96 px.
            let collapsed = if matches!(style.white_space, WhiteSpace::Pre | WhiteSpace::PreWrap) {
                text.to_owned()
            } else {
                // Collapse runs to one space but keep that space: an interior
                // whitespace node between two inline elements is a real word
                // separator (`title (domain)` in Hacker News' table).
                let mut out = String::with_capacity(text.len());
                let mut in_space = false;
                for ch in text.chars() {
                    if ch.is_whitespace() {
                        if !in_space {
                            out.push(' ');
                            in_space = true;
                        }
                    } else {
                        out.push(ch);
                        in_space = false;
                    }
                }
                out
            };
            let max_content = crate::inline::measure_text_width(measurer, &collapsed, style);
            let min_content = if matches!(style.white_space, WhiteSpace::Nowrap | WhiteSpace::Pre) {
                max_content
            } else {
                collapsed
                    .split_whitespace()
                    .map(|word| crate::inline::measure_text_width(measurer, word, style))
                    .fold(0.0_f32, f32::max)
            };
            *minimum = minimum.max(min_content);
            *maximum = maximum.max(max_content);
        }
        BoxType::InlineNode(_) => {
            if let Some(style) = layout_box.style.as_ref() {
                let edges =
                    resolve_length(style.margin.left, style.calc_lengths.margin_left, cb_width)
                        + resolve_length(
                            style.margin.right,
                            style.calc_lengths.margin_right,
                            cb_width,
                        )
                        + style.border_width.left
                        + style.border_width.right
                        + resolve_length(
                            style.padding.left,
                            style.calc_lengths.padding_left,
                            cb_width,
                        )
                        + resolve_length(
                            style.padding.right,
                            style.calc_lengths.padding_right,
                            cb_width,
                        );
                let nowrap = matches!(style.white_space, WhiteSpace::Nowrap | WhiteSpace::Pre);
                let mut inner_min = 0.0_f32;
                let mut inner_max = 0.0_f32;
                let (first, last) = contributing_child_range(layout_box);
                for (index, child) in layout_box.children.iter().enumerate() {
                    if index < first || index > last {
                        continue;
                    }
                    // Absolutely positioned descendants do not contribute to intrinsic
                    // widths (CSS 2.2 §10.3.5).
                    if child.style.as_ref().is_some_and(|child_style| {
                        matches!(child_style.position, Position::Absolute | Position::Fixed)
                    }) {
                        continue;
                    }
                    let (child_min, child_max) = measure_subtree(child, cb_width, measurer, memo);
                    inner_min = if nowrap {
                        inner_min + child_min
                    } else {
                        inner_min.max(child_min)
                    };
                    inner_max += child_max;
                }
                *minimum = minimum.max(inner_min + edges);
                *maximum = maximum.max(inner_max + edges);
            }
        }
        BoxType::BlockNode(_)
        | BoxType::AnonymousBlock
        | BoxType::InlineBlock(_)
        | BoxType::TableCell(_)
        | BoxType::TableCaption(_)
        | BoxType::Table(_)
        | BoxType::InlineTable(_)
        | BoxType::TableRowGroup(_)
        | BoxType::TableRow(_)
        | BoxType::AnonymousTableRow
        | BoxType::AnonymousTableCell => {
            if let Some(style) = layout_box.style.as_ref() {
                // A definite `width` on a block is its intrinsic contribution even when the
                // box has no in-flow children (CSS Sizing 3 §3). HN's `.votearrow` is exactly
                // that: `<a><div width:10px; margin:0 2px></div></a>` inside a table cell.
                // Without this, the cell collapsed to the bare 4px margin width and the
                // background SVG bled over the first letter of the story title.
                let definite_width = matches!(
                    layout_box.box_type,
                    BoxType::BlockNode(_) | BoxType::InlineBlock(_)
                );
                let margins =
                    resolve_length(style.margin.left, style.calc_lengths.margin_left, cb_width)
                        + resolve_length(
                            style.margin.right,
                            style.calc_lengths.margin_right,
                            cb_width,
                        );
                let decoration = style.border_width.left
                    + style.border_width.right
                    + resolve_length(
                        style.padding.left,
                        style.calc_lengths.padding_left,
                        cb_width,
                    )
                    + resolve_length(
                        style.padding.right,
                        style.calc_lengths.padding_right,
                        cb_width,
                    );
                let edges = margins + decoration;
                let is_flex_row = (style.display == Display::Flex || style.is_inline_flex)
                    && matches!(
                        style.flex_direction,
                        FlexDirection::Row | FlexDirection::RowReverse
                    );
                let flex_nowrap = is_flex_row && style.flex_wrap == FlexWrap::NoWrap;
                let mut inner_min = 0.0_f32;
                let mut inner_max = 0.0_f32;
                let mut flex_items = 0usize;
                let (first, last) = contributing_child_range(layout_box);
                for (index, child) in layout_box.children.iter().enumerate() {
                    if index < first || index > last {
                        continue;
                    }
                    // Absolutely positioned descendants do not contribute to intrinsic
                    // widths (CSS 2.2 §10.3.5).
                    if child.style.as_ref().is_some_and(|child_style| {
                        matches!(child_style.position, Position::Absolute | Position::Fixed)
                    }) {
                        continue;
                    }
                    // CSS 2.1 §17.4: a caption is outside the table's grid and does not
                    // size the table; the columns (cells) do. A floated table whose
                    // caption is a long sentence must still shrink to its image.
                    if matches!(
                        layout_box.box_type,
                        BoxType::Table(_) | BoxType::InlineTable(_)
                    ) && matches!(child.box_type, BoxType::TableCaption(_))
                    {
                        continue;
                    }
                    let (child_min, child_max) = measure_subtree(child, cb_width, measurer, memo);
                    if is_flex_row {
                        flex_items += 1;
                        // CSS Sizing 3 §5: a flex row's max-content size is the
                        // sum of its items' max-content contributions. The flex
                        // base size of each item rounds the measured content
                        // box up (CSS Flexbox 1 §9.2 step 3D), so round the
                        // contribution the same way; otherwise the container
                        // is a few pixels short and its last item wraps.
                        inner_max += child_max.ceil();
                        inner_min = if flex_nowrap {
                            inner_min + child_min
                        } else {
                            inner_min.max(child_min)
                        };
                    } else if child.is_float {
                        // CSS 2.2 §9.5: consecutive floats sit side by side, so a
                        // container's max-content size is their sum. Taking the
                        // maximum made IANA's `#nav` (float: right, four float: left
                        // items) shrink to one link and stack the rest vertically.
                        inner_min = inner_min.max(child_min);
                        inner_max += child_max;
                    } else if is_inline_level(child) && is_in_flow(child) {
                        // Inline-level siblings share a line: the max-content size of the
                        // line is the sum of the runs, not the widest one (CSS Sizing 3
                        // §5.1). Taking the maximum made `float: right` spans holding two
                        // links shrink to the longest link and wrap — suckless.org's
                        // "download source" menu stacked onto two lines.
                        inner_min = inner_min.max(child_min);
                        inner_max += child_max;
                    } else {
                        inner_min = inner_min.max(child_min);
                        inner_max = inner_max.max(child_max);
                    }
                }
                if is_flex_row && flex_items > 1 {
                    let gap = crate::calc::sanitize(resolve_length(
                        style.column_gap,
                        style.calc_lengths.column_gap,
                        cb_width,
                    ))
                    .max(0.0);
                    let total_gap = gap * (flex_items - 1) as f32;
                    inner_max += total_gap;
                    if flex_nowrap {
                        inner_min += total_gap;
                    }
                }
                *minimum = minimum.max(inner_min + edges);
                *maximum = maximum.max(inner_max + edges);

                // CSS Sizing 3 §3: a definite preferred size gives a definite intrinsic
                // contribution, so children (even overflowing ones) cannot shrink the box
                // below its declared width. Clamp it with min/max-width first.
                if definite_width && let Some(specified) = intrinsic_width(style) {
                    let min =
                        resolve_min_max(style.min_width, style.calc_lengths.min_width, cb_width)
                            .unwrap_or(0.0)
                            .max(0.0);
                    let max =
                        resolve_min_max(style.max_width, style.calc_lengths.max_width, cb_width)
                            .map(|value| value.max(0.0));
                    let contribution = if style.box_sizing == BoxSizing::BorderBox {
                        let border_box = specified.max(min).max(0.0);
                        let border_box = max.map_or(border_box, |max| border_box.min(max));
                        border_box.max(decoration) + margins
                    } else {
                        let content = specified.max(min).max(0.0);
                        let content = max.map_or(content, |max| content.min(max));
                        content + decoration + margins
                    };
                    *minimum = minimum.max(contribution);
                    *maximum = maximum.max(contribution);
                }
            }
        }
        BoxType::Replaced(_) => {
            let (natural_width, natural_height) =
                layout_box.intrinsic_size.unwrap_or((300.0, 150.0));
            let style = layout_box.style.as_ref();
            let margins = style.map_or(0.0, |style| {
                resolve_length(style.margin.left, style.calc_lengths.margin_left, cb_width)
                    + resolve_length(
                        style.margin.right,
                        style.calc_lengths.margin_right,
                        cb_width,
                    )
            });
            let decoration = style.map_or(0.0, |style| {
                style.border_width.left
                    + style.border_width.right
                    + resolve_length(
                        style.padding.left,
                        style.calc_lengths.padding_left,
                        cb_width,
                    )
                    + resolve_length(
                        style.padding.right,
                        style.calc_lengths.padding_right,
                        cb_width,
                    )
            });
            let edges = margins + decoration;
            // CSS Sizing 3 §5: a replaced element's intrinsic contribution uses its
            // *computed* width, not always its natural width. A definite height with
            // `width: auto` derives the width through the intrinsic aspect ratio
            // (HTML §4.10.5: `<img height=...>` and `.navbar .logo { height: 2rem }`).
            // PostgreSQL's 540x557 logo is 31px wide in Chrome; using the raw 540px
            // here pushed the nav collapse onto its own line.
            let specified_width = style.and_then(|style| intrinsic_width(style));
            let specified_height = style.and_then(|style| {
                if let Some(calc) = style.calc_lengths.height {
                    (calc.percent == 0.0).then(|| crate::calc::sanitize(calc.px))
                } else {
                    match style.height {
                        Length::Px(px) => Some(crate::calc::sanitize(px)),
                        _ => None,
                    }
                }
            });
            let border_box = style.is_some_and(|style| style.box_sizing == BoxSizing::BorderBox);
            let content_width = if let Some(width) = specified_width {
                if border_box {
                    (width - decoration).max(0.0)
                } else {
                    width
                }
            } else if let Some(height) = specified_height {
                let ratio = style
                    .and_then(|style| {
                        crate::block::aspect_ratio_for_box(style, true, layout_box.intrinsic_size)
                    })
                    .or_else(|| (natural_height > 0.0).then_some(natural_width / natural_height));
                let height = if border_box {
                    (height - decoration).max(0.0)
                } else {
                    height
                };
                ratio.map_or(natural_width, |ratio| height * ratio)
            } else {
                natural_width
            };
            let contribution = content_width + edges;
            *minimum = minimum.max(contribution);
            *maximum = maximum.max(contribution);
        }
        BoxType::LineBox | BoxType::LineBreak | BoxType::TableColumn(_) => {}
    }
}
