/// Fast path for plain tables: `border-collapse: separate`, `table-layout: auto` and
/// no `rowspan` cells.
///
/// This is the original allocation-light streaming implementation: rows/cells are laid
/// out in place without building a grid occupancy matrix, without running the collapsed
/// border conflict pass and without rebuilding the cell/row tree. It produces exactly
/// the same geometry as the advanced path for this subset.
use super::MAX_TABLE_COLUMNS;

use crate::block::{
    IntrinsicMemo, PositioningContext, intrinsic_content_widths, layout_box_contents,
    resolve_horizontal_edges, resolve_vertical_edges, translate_box,
};
use crate::box_tree::{BoxType, LayoutBox};
use crate::inline::TextMeasurer;
use megi_core::geometry::EdgeSizes;
use megi_css::{BorderCollapse, CaptionSide, Length, Position, VerticalAlign};

use super::DEFAULT_BORDER_SPACING;

mod columns;
use columns::*;

/// Metadata of one table cell needed to compute column widths.
pub(super) struct CellMetrics {
    column: usize,
    colspan: usize,
    min_width: f32,
    max_width: f32,
    /// CSS 2.1 §17.5.2.2: a percentage `width` on a single-column cell fixes a
    /// share of the table instead of a content width.
    percent: Option<f32>,
}

/// Mutable state shared while laying out rows.
struct RowLayoutCtx<'a> {
    column_widths: &'a [f32],
    column_count: usize,
    spacing_h: f32,
    spacing_v: f32,
    grid_x: f32,
    grid_width: f32,
    table_content_width: f32,
    measurer: &'a dyn TextMeasurer,
    pos: PositioningContext<'a>,
    row_top: f32,
}

/// Lays out a `display: table` box (its content position/width were resolved by the
/// block layout algorithm before this call).
pub(super) fn layout_table(
    table: &mut LayoutBox,
    _cb_height: Option<f32>,
    definite_height: Option<f32>,
    measurer: &dyn TextMeasurer,
    pos: PositioningContext<'_>,
) {
    // Copy the few used style values instead of cloning the whole `ComputedStyle`
    // (this runs once per table; the bench document has ~1k tables).
    let (mut spacing_h, mut spacing_v, border_collapse, caption_side, specified_width) =
        match table.style.as_ref() {
            Some(style) => {
                let (horizontal, vertical) = border_spacing(style);
                (
                    horizontal,
                    vertical,
                    style.border_collapse,
                    style.caption_side,
                    matches!(style.width, Length::Px(_) | Length::Percent(_))
                        || style.calc_lengths.width.is_some(),
                )
            }
            None => {
                let initial = megi_css::ComputedStyle::initial();
                let (horizontal, vertical) = border_spacing(&initial);
                (
                    horizontal,
                    vertical,
                    initial.border_collapse,
                    initial.caption_side,
                    false,
                )
            }
        };
    if border_collapse == BorderCollapse::Collapse {
        // Collapsing borders: no spacing between cells (partial: no border conflict
        // resolution, documented).
        spacing_h = 0.0;
        spacing_v = 0.0;
    }

    let table_x = table.dimensions.content.x;
    let table_y = table.dimensions.content.y;
    let available_width = table.dimensions.content.width;

    // ---- 1. Caption (above or below the grid) ----------------------------------
    let caption_first = caption_side != CaptionSide::Bottom;
    let mut y = table_y;
    if caption_first {
        y += layout_captions(table, table_x, y, available_width, measurer, pos);
    }

    // ---- 2. Column widths: min/max content per column (§17.5.2) ----------------
    let (column_count, columns, percents) =
        compute_column_widths(table, available_width, measurer, pos.memo);
    // `border-spacing` applies between columns *and* at the table edges (separate model).
    let outer_spacing = spacing_h * (column_count + 1) as f32;
    let sum_min: f32 = columns.iter().map(|column| column.0).sum::<f32>() + outer_spacing;
    let sum_max: f32 = columns.iter().map(|column| column.1).sum::<f32>() + outer_spacing;

    // ---- 3. Table width and column distribution --------------------------------
    // CSS 2.1 §17.5.2.2: a percentage column ties the table width to the fixed
    // columns. Solve `fixed = (1 - sum(percent)) * width` so the percentage cells
    // keep their share instead of swallowing the whole table.
    let percent_total: f32 = percents.iter().flatten().sum::<f32>();
    let fixed_max: f32 = columns
        .iter()
        .zip(&percents)
        .filter(|(_, percent)| percent.is_none())
        .map(|(column, _)| column.1)
        .sum::<f32>()
        + outer_spacing;
    let table_content_width = if specified_width {
        available_width
    } else if percent_total > 0.0 {
        let proposed = fixed_max / (1.0 - percent_total.min(0.999)).max(0.001);
        sum_min.max(proposed.min(available_width))
    } else {
        // Auto width: min(max(minimum, available), preferred) (CSS 2.1 §17.5.2).
        sum_min.max(sum_max.min(available_width))
    };
    let target_column_sum = (table_content_width - outer_spacing).max(0.0);
    let mut column_widths: Vec<f32> = vec![0.0; columns.len()];
    let mut remaining = target_column_sum;
    for (index, percent) in percents.iter().enumerate() {
        if let Some(percent) = *percent {
            let width = (percent * target_column_sum).max(columns[index].0);
            column_widths[index] = width;
            remaining -= width;
        }
    }
    for (index, column) in columns.iter().enumerate() {
        if percents[index].is_none() {
            column_widths[index] = column.0;
            remaining -= column.0;
        }
    }
    if remaining < -0.5 {
        // Narrower than the columns' min-content: the declared width wins and the content
        // overflows, so distribute the space left by the percentage columns in proportion to
        // each column's preferred width. CSS 2.2 §17.5.2.2 leaves this to the UA.
        let flexible: Vec<usize> = (0..columns.len())
            .filter(|index| percents[*index].is_none())
            .collect();
        let reserved: f32 = (0..columns.len())
            .filter(|index| percents[*index].is_some())
            .map(|index| column_widths[index])
            .sum();
        let space = (target_column_sum - reserved).max(0.0);
        let basis: f32 = flexible
            .iter()
            .map(|index| columns[*index].1.max(0.0))
            .sum();
        if !flexible.is_empty() {
            for index in &flexible {
                column_widths[*index] = if basis > 0.0 {
                    space * columns[*index].1.max(0.0) / basis
                } else {
                    space / flexible.len() as f32
                };
            }
        }
    }
    if remaining > 0.0 {
        let flexible: Vec<usize> = (0..columns.len())
            .filter(|index| percents[*index].is_none())
            .collect();
        let total_growth: f32 = flexible
            .iter()
            .map(|index| (columns[*index].1 - columns[*index].0).max(0.0))
            .sum();
        if total_growth > 0.0 {
            for index in &flexible {
                column_widths[*index] +=
                    remaining * (columns[*index].1 - columns[*index].0).max(0.0) / total_growth;
            }
        } else if !flexible.is_empty() {
            let share = remaining / flexible.len() as f32;
            for index in &flexible {
                column_widths[*index] += share;
            }
        } else {
            let share = remaining / column_count.max(1) as f32;
            for width in &mut column_widths {
                *width += share;
            }
        }
    }
    table.dimensions.content.width = table_content_width;

    // ---- 4. Rows and cells -----------------------------------------------------
    let mut ctx = RowLayoutCtx {
        column_widths: &column_widths,
        column_count,
        spacing_h,
        spacing_v,
        grid_x: table_x + spacing_h,
        grid_width: (table_content_width - 2.0 * spacing_h).max(0.0),
        table_content_width,
        measurer,
        pos,
        row_top: y + spacing_v,
    };
    for child in &mut table.children {
        if is_row(child) {
            ctx.row_top = layout_row(&mut ctx, child);
        } else if matches!(child.box_type, BoxType::TableRowGroup(_)) {
            for row in &mut child.children {
                if is_row(row) {
                    ctx.row_top = layout_row(&mut ctx, row);
                }
            }
        } else if matches!(child.box_type, BoxType::TableColumn(_)) {
            child.dimensions.content = megi_core::geometry::Rect::new(table_x, table_y, 0.0, 0.0);
        }
    }
    let row_count = count_rows(table);

    // ---- 5. Row group geometry --------------------------------------------------
    layout_row_groups(table, ctx.grid_x, ctx.grid_width);

    // ---- 6. Table content height -----------------------------------------------
    let mut content_height = if row_count > 0 {
        (ctx.row_top - table_y).max(0.0)
    } else {
        0.0
    };
    if !caption_first {
        let caption_y = table_y + content_height;
        content_height += layout_captions(
            table,
            table_x,
            caption_y,
            table_content_width,
            measurer,
            pos,
        );
    }
    if let Some(height) = definite_height {
        content_height = content_height.max(height);
    }
    table.dimensions.content.height = content_height;

    // Tables do not run the normal block contents pass, so their absolutely
    // positioned children are laid out here.
    layout_absolutely_positioned_table_children(table, pos, measurer);
}

/// Lays out the captions of a table box starting at `y`, returning the height used.
fn layout_captions(
    table: &mut LayoutBox,
    x: f32,
    y: f32,
    width: f32,
    measurer: &dyn TextMeasurer,
    pos: PositioningContext<'_>,
) -> f32 {
    let mut total = 0.0;
    let mut current_y = y;
    for child in &mut table.children {
        if !matches!(child.box_type, BoxType::TableCaption(_)) {
            continue;
        }
        resolve_vertical_edges(child, width);
        resolve_horizontal_edges(child, width);
        // #1708: shrink-to-fit caption centered over the table (CSS 2.1 §17.4).
        crate::block::calculate_shrink_to_fit_width(child, width, width, measurer, pos.memo);
        let edges_h = child.dimensions.padding.left
            + child.dimensions.padding.right
            + child.dimensions.border.left
            + child.dimensions.border.right;
        let caption_outer = child.dimensions.content.width + edges_h;
        child.dimensions.content.x = x
            + (width - caption_outer).max(0.0) / 2.0
            + child.dimensions.border.left
            + child.dimensions.padding.left;
        child.dimensions.content.y =
            current_y + child.dimensions.border.top + child.dimensions.padding.top;
        layout_box_contents(child, None, false, measurer, pos);
        let height = child.dimensions.padding.top
            + child.dimensions.padding.bottom
            + child.dimensions.border.top
            + child.dimensions.border.bottom
            + child.dimensions.content.height;
        current_y += height;
        total += height;
    }
    total
}

/// Lays out one row (cells, row height, cell vertical alignment) and returns the next
/// row top (including the vertical border spacing).
fn layout_row(ctx: &mut RowLayoutCtx<'_>, row: &mut LayoutBox) -> f32 {
    row.dimensions.content.x = ctx.grid_x;
    row.dimensions.content.y = ctx.row_top;
    row.dimensions.content.width = ctx.grid_width;
    row.dimensions.padding = EdgeSizes::ZERO;
    row.dimensions.border = EdgeSizes::ZERO;
    row.dimensions.margin = EdgeSizes::ZERO;

    let mut column = 0usize;
    let mut row_height = 0.0_f32;
    for cell in row.children.iter_mut().filter(|cell| is_cell(cell)) {
        let colspan = usize::from(cell.colspan.max(1));
        let start = column.min(ctx.column_count.saturating_sub(1));
        let end = (column + colspan).min(ctx.column_count);
        let end = end.max(start + 1);
        let span_spacing = ctx.spacing_h * (end.saturating_sub(start + 1)) as f32;
        let border_box_width: f32 =
            ctx.column_widths[start..end].iter().sum::<f32>() + span_spacing;
        let cell_x = ctx.grid_x
            + ctx.column_widths[..start].iter().sum::<f32>()
            + ctx.spacing_h * start as f32;

        resolve_vertical_edges(cell, ctx.table_content_width);
        resolve_horizontal_edges(cell, ctx.table_content_width);
        let edges_h = cell.dimensions.padding.left
            + cell.dimensions.padding.right
            + cell.dimensions.border.left
            + cell.dimensions.border.right;
        cell.dimensions.content.width = (border_box_width - edges_h).max(0.0);
        cell.dimensions.content.x =
            cell_x + cell.dimensions.border.left + cell.dimensions.padding.left;
        cell.dimensions.content.y =
            ctx.row_top + cell.dimensions.border.top + cell.dimensions.padding.top;
        layout_box_contents(cell, None, false, ctx.measurer, ctx.pos);
        row_height = row_height.max(
            cell.dimensions.padding.top
                + cell.dimensions.padding.bottom
                + cell.dimensions.border.top
                + cell.dimensions.border.bottom
                + cell.dimensions.content.height,
        );
        column = end;
    }
    // CSS 2.2 §17.5.3: a specified `height` on the row box is the row's *minimum*
    // height. Classic zero-spacing layouts (Hacker News and friends) rely on empty
    // `<tr style="height:5px">` spacer rows, whose cell-based height is zero.
    if let Some(minimum) = row.style.as_ref().and_then(|style| match style.height {
        Length::Px(px) if px.is_finite() && px > 0.0 => Some(px),
        _ => None,
    }) {
        row_height = row_height.max(minimum);
    }
    row.dimensions.content.height = row_height;

    // Second pass: stretch cells to the row height and apply vertical-align.
    for cell in row.children.iter_mut().filter(|cell| is_cell(cell)) {
        let edges_v = cell.dimensions.padding.top
            + cell.dimensions.padding.bottom
            + cell.dimensions.border.top
            + cell.dimensions.border.bottom;
        let content_height = (row_height - edges_v).max(0.0);
        let intrinsic_height = cell.dimensions.content.height;
        let offset = match cell
            .style
            .as_ref()
            .map_or(VerticalAlign::Top, |style| style.vertical_align)
        {
            VerticalAlign::Middle => ((content_height - intrinsic_height) / 2.0).max(0.0),
            VerticalAlign::Bottom => (content_height - intrinsic_height).max(0.0),
            // `baseline` in a table cell is approximated by top alignment.
            _ => 0.0,
        };
        cell.dimensions.content.height = content_height;
        if offset > 0.0 {
            for child in &mut cell.children {
                translate_box(child, 0.0, offset);
            }
        }
    }

    ctx.row_top + row_height + ctx.spacing_v
}

/// Positions row groups as the union of their rows (CSS 2.1 §17.2.1: row groups have
/// no box decoration in the separate borders model).
fn layout_row_groups(table: &mut LayoutBox, grid_x: f32, grid_width: f32) {
    for group in &mut table.children {
        if !matches!(group.box_type, BoxType::TableRowGroup(_)) {
            continue;
        }
        let mut top: Option<f32> = None;
        let mut bottom = 0.0_f32;
        for row in &group.children {
            if !is_row(row) {
                continue;
            }
            let row_top = row.dimensions.content.y;
            let row_bottom = row_top + row.dimensions.content.height;
            top = Some(top.map_or(row_top, |value: f32| value.min(row_top)));
            bottom = bottom.max(row_bottom);
        }
        let top = top.unwrap_or(group.dimensions.content.y);
        group.dimensions.content.x = grid_x;
        group.dimensions.content.y = top;
        group.dimensions.content.width = grid_width;
        group.dimensions.content.height = (bottom - top).max(0.0);
        group.dimensions.padding = EdgeSizes::ZERO;
        group.dimensions.border = EdgeSizes::ZERO;
        group.dimensions.margin = EdgeSizes::ZERO;
    }
}

/// Lays out absolutely positioned children of the table box (tables bypass the normal
/// block contents pass).
fn layout_absolutely_positioned_table_children(
    table: &mut LayoutBox,
    pos: PositioningContext<'_>,
    measurer: &dyn TextMeasurer,
) {
    let static_positions: Vec<(usize, f32, f32)> = table
        .children
        .iter()
        .enumerate()
        .filter(|(_, child)| {
            matches!(
                child.style.as_ref().map(|style| style.position),
                Some(Position::Absolute | Position::Fixed)
            )
        })
        .map(|(index, _)| {
            (
                index,
                table.dimensions.content.x,
                table.dimensions.content.y,
            )
        })
        .collect();
    // Same two-phase path as the advanced engine: an abspos table child is a real box and
    // must have its subtree laid out (#694).
    let cb = table.dimensions.content;
    let cb_height = Some(cb.height);
    for &(index, static_x, static_y) in &static_positions {
        if let Some(child) = table.children.get_mut(index) {
            crate::block::layout_absolutely_positioned(
                child, cb, cb_height, static_x, static_y, pos, measurer,
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Structure helpers
// ---------------------------------------------------------------------------

pub(super) fn is_row(layout_box: &LayoutBox) -> bool {
    matches!(
        layout_box.box_type,
        BoxType::TableRow(_) | BoxType::AnonymousTableRow
    )
}

pub(super) fn is_cell(layout_box: &LayoutBox) -> bool {
    matches!(
        layout_box.box_type,
        BoxType::TableCell(_) | BoxType::AnonymousTableCell
    )
}

/// Immutable rows in document order (direct rows and rows inside row groups).
pub(super) fn count_rows(table: &LayoutBox) -> usize {
    let mut count = 0usize;
    for child in &table.children {
        if is_row(child) {
            count += 1;
        } else if matches!(child.box_type, BoxType::TableRowGroup(_)) {
            count += child.children.iter().filter(|row| is_row(row)).count();
        }
    }
    count
}

/// Min/max content widths of a cell, including its own horizontal decoration.
pub(super) fn cell_intrinsic_widths(
    cell: &mut LayoutBox,
    available_width: f32,
    measurer: &dyn TextMeasurer,
    memo: &IntrinsicMemo,
) -> (f32, f32) {
    resolve_horizontal_edges(cell, available_width);
    let (minimum, maximum) = intrinsic_content_widths(cell, available_width, measurer, memo);
    // See the advanced path: an empty cell's intrinsic width is zero (#695).
    super::clamp_cell_max_width(cell, available_width, minimum.max(0.0), maximum.max(0.0))
}
