use super::*;

/// Normalizes children inside a block container box per CSS 2.2 §9.2.1.1.
///
/// If a block container has both inline-level and block-level children, contiguous runs
/// of inline-level children are wrapped into an [`BoxType::AnonymousBlock`] box. Runs
/// consisting solely of collapsible whitespace are discarded: they are insignificant
/// between block-level siblings and would otherwise create phantom vertical gaps in
/// pretty-printed HTML (audit finding F-02).
pub(super) fn normalize_block_children(
    children: Vec<LayoutBox>,
    inherited_style: Option<&Arc<ComputedStyle>>,
    needs_wrapping: bool,
) -> Vec<LayoutBox> {
    // `needs_wrapping` is the `has_block && has_inline` scan already performed by the
    // caller for the anonymous-style decision, so pure-block/pure-inline children avoid a
    // second pair of scans over the child list.
    if !needs_wrapping {
        return children;
    }

    let anonymous_style = inherited_style.cloned();
    let mut normalized = Vec::new();
    let mut current_inline_run: Vec<LayoutBox> = Vec::new();

    for child in children {
        if child.is_block() || child.is_block_level_replaced() {
            flush_inline_run(&mut current_inline_run, &mut normalized, &anonymous_style);
            normalized.push(child);
        } else {
            current_inline_run.push(child);
        }
    }

    flush_inline_run(&mut current_inline_run, &mut normalized, &anonymous_style);
    normalized
}

/// CSS 2.2 §9.2.1.1: an inline box that contains block-level children is broken up.
///
/// The inline box is split into fragments around every block-level descendant and the
/// blocks move out, so the surrounding block container can place them as siblings inside
/// anonymous block boxes (`normalize_block_children`). Without this split the blocks stay
/// nested inside the inline box and are laid out inside its line box, which paints them
/// on top of each other (www.google.com writes `<span id="footer"><div>…</div><p>…</p></span>`).
pub(super) fn split_blocks_out_of_inlines(children: Vec<LayoutBox>) -> Vec<LayoutBox> {
    // Fast path: `split_inline_box` only splits an inline box with a
    // direct block-level child; every other child passes through
    // unchanged (as a fresh one-element Vec). When no child qualifies,
    // the output sequence is exactly the input, so return it without
    // allocating the output Vec or one Vec per child.
    let needs_split = children.iter().any(|child| {
        matches!(child.box_type, BoxType::InlineNode(_))
            && child
                .children
                .iter()
                .any(|grandchild| grandchild.is_block() || grandchild.is_block_level_replaced())
    });
    if !needs_split {
        return children;
    }
    let mut out = Vec::with_capacity(children.len());
    for child in children {
        out.extend(split_inline_box(child));
    }
    out
}

/// Splits one box into the sequence that replaces it: inline fragments plus the
/// block-level descendants pulled out of it. Non-inline boxes pass through unchanged.
fn split_inline_box(mut node: LayoutBox) -> Vec<LayoutBox> {
    if !matches!(node.box_type, BoxType::InlineNode(_))
        || !node
            .children
            .iter()
            .any(|child| child.is_block() || child.is_block_level_replaced())
    {
        return vec![node];
    }
    let inline_type = node.box_type.clone();
    let inline_style = node.style.clone();
    let position = node.position;
    let z_index = node.z_index;
    let opacity = node.opacity;
    let clip = node.clip;
    let inherited_clip = node.inherited_clip;
    let is_top_layer = node.is_top_layer;
    let top_layer_order = node.top_layer_order;
    let backdrop_color = node.backdrop_color;
    let is_pseudo = node.is_pseudo;
    let fragment = |children: Vec<LayoutBox>| {
        let mut boxed = LayoutBox::with_shared_style(inline_type.clone(), inline_style.clone());
        boxed.children = children;
        boxed.position = position;
        boxed.z_index = z_index;
        boxed.opacity = opacity;
        boxed.clip = clip;
        boxed.inherited_clip = inherited_clip;
        boxed.is_top_layer = is_top_layer;
        boxed.top_layer_order = top_layer_order;
        boxed.backdrop_color = backdrop_color;
        boxed.is_pseudo = is_pseudo;
        boxed
    };
    let mut out = Vec::new();
    let mut run: Vec<LayoutBox> = Vec::new();
    for child in std::mem::take(&mut node.children) {
        for candidate in split_inline_box(child) {
            if candidate.is_block() || candidate.is_block_level_replaced() {
                if !run.is_empty() {
                    out.push(fragment(std::mem::take(&mut run)));
                }
                out.push(candidate);
            } else {
                run.push(candidate);
            }
        }
    }
    if !run.is_empty() {
        out.push(fragment(run));
    }
    out
}

/// Wraps a contiguous run of inline-level children in an anonymous block, unless the
/// run is made of collapsible whitespace only.
pub(super) fn flush_inline_run(
    run: &mut Vec<LayoutBox>,
    normalized: &mut Vec<LayoutBox>,
    anonymous_style: &Option<Arc<ComputedStyle>>,
) {
    if run.is_empty() {
        return;
    }
    let significant = run.iter().any(|c| !is_collapsible_whitespace_box(c));
    if significant {
        let mut anon =
            LayoutBox::with_shared_style(BoxType::AnonymousBlock, anonymous_style.clone());
        anon.children = std::mem::take(run);
        normalized.push(anon);
    } else {
        run.clear();
    }
}

/// Wraps cells found directly inside a table box into an anonymous row (CSS 2.1
/// §17.2.1). Other stray children are wrapped into an anonymous row + cell.
pub(super) fn table_fixup_children(
    children: Vec<LayoutBox>,
    inherited_style: Option<&Arc<ComputedStyle>>,
) -> Vec<LayoutBox> {
    // Fast path: with only row-level children (no stray cells or other
    // content to wrap, no ignorable whitespace to drop) the loop below
    // pushes every child through in order, so the input is the output.
    let needs_fixup = children.iter().any(|child| {
        !matches!(
            child.box_type,
            BoxType::TableRow(_)
                | BoxType::TableRowGroup(_)
                | BoxType::TableCaption(_)
                | BoxType::TableColumn(_)
        )
    });
    if !needs_fixup {
        return children;
    }
    let mut out = Vec::new();
    let mut pending_cells: Vec<LayoutBox> = Vec::new();
    let mut pending_other: Vec<LayoutBox> = Vec::new();
    for child in children {
        match child.box_type {
            BoxType::TableCell(_) => {
                flush_other_children(&mut pending_other, &mut out, inherited_style);
                pending_cells.push(child);
            }
            BoxType::TableRow(_)
            | BoxType::TableRowGroup(_)
            | BoxType::TableCaption(_)
            | BoxType::TableColumn(_) => {
                flush_cells(&mut pending_cells, &mut out, inherited_style);
                flush_other_children(&mut pending_other, &mut out, inherited_style);
                out.push(child);
            }
            _ => {
                // CSS 2.2 §17.2.1 wraps stray table content in an anonymous row and cell,
                // but collapsible whitespace between the rows is not content: wrapping it
                // added an extra row per newline, which then absorbed the rowspan height
                // distribution (pjrc.com's header put its logo in a row of its own).
                if is_ignorable_whitespace(&child) {
                    continue;
                }
                flush_cells(&mut pending_cells, &mut out, inherited_style);
                pending_other.push(child);
            }
        }
    }
    flush_cells(&mut pending_cells, &mut out, inherited_style);
    flush_other_children(&mut pending_other, &mut out, inherited_style);
    out
}

/// Whether `child` is a text run that resolves to nothing once white space collapses.
fn is_ignorable_whitespace(child: &LayoutBox) -> bool {
    let BoxType::TextNode(text) = &child.box_type else {
        return false;
    };
    let collapsing = child.style.as_ref().is_none_or(|style| {
        !matches!(
            style.white_space,
            megi_css::WhiteSpace::Pre | megi_css::WhiteSpace::PreWrap
        )
    });
    collapsing && text.chars().all(char::is_whitespace)
}

pub(super) fn flush_cells(
    cells: &mut Vec<LayoutBox>,
    out: &mut Vec<LayoutBox>,
    inherited_style: Option<&Arc<ComputedStyle>>,
) {
    if cells.is_empty() {
        return;
    }
    let mut row =
        LayoutBox::with_shared_style(BoxType::AnonymousTableRow, inherited_style.cloned());
    row.children = std::mem::take(cells);
    out.push(row);
}

pub(super) fn flush_other_children(
    children: &mut Vec<LayoutBox>,
    out: &mut Vec<LayoutBox>,
    inherited_style: Option<&Arc<ComputedStyle>>,
) {
    if children.is_empty() {
        return;
    }
    let mut cell =
        LayoutBox::with_shared_style(BoxType::AnonymousTableCell, inherited_style.cloned());
    cell.children = std::mem::take(children);
    let mut row =
        LayoutBox::with_shared_style(BoxType::AnonymousTableRow, inherited_style.cloned());
    row.children.push(cell);
    out.push(row);
}

/// Children of a row group: rows are kept, stray cells/content are wrapped in an
/// anonymous row (CSS 2.1 §17.2.1).
pub(super) fn row_group_fixup_children(
    children: Vec<LayoutBox>,
    inherited_style: Option<&Arc<ComputedStyle>>,
) -> Vec<LayoutBox> {
    // Fast path: all children already rows — the pending buffer stays
    // empty and every child passes through in order.
    if children
        .iter()
        .all(|child| matches!(child.box_type, BoxType::TableRow(_)))
    {
        return children;
    }
    let mut out = Vec::new();
    let mut pending: Vec<LayoutBox> = Vec::new();
    for child in children {
        if matches!(child.box_type, BoxType::TableRow(_)) {
            flush_cells(&mut pending, &mut out, inherited_style);
            out.push(child);
        } else {
            pending.push(child);
        }
    }
    flush_cells(&mut pending, &mut out, inherited_style);
    out
}

/// Children of a row: cells are kept, stray content is wrapped in an anonymous cell
/// (CSS 2.1 §17.2.1).
pub(super) fn row_fixup_children(
    children: Vec<LayoutBox>,
    inherited_style: Option<&Arc<ComputedStyle>>,
) -> Vec<LayoutBox> {
    // Fast path: all children already cells — the pending buffer stays
    // empty and every child passes through in order.
    if children
        .iter()
        .all(|child| matches!(child.box_type, BoxType::TableCell(_)))
    {
        return children;
    }
    let mut out = Vec::new();
    let mut pending: Vec<LayoutBox> = Vec::new();
    for child in children {
        if matches!(child.box_type, BoxType::TableCell(_)) {
            flush_other_children(&mut pending, &mut out, inherited_style);
            out.push(child);
        } else {
            pending.push(child);
        }
    }
    // Stray content goes in an anonymous cell appended as a sibling row? CSS wraps it
    // in an anonymous cell inside the same row; flush as an inline cell.
    if !pending.is_empty() {
        let mut cell =
            LayoutBox::with_shared_style(BoxType::AnonymousTableCell, inherited_style.cloned());
        cell.children = pending;
        out.push(cell);
    }
    out
}
