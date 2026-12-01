//! Cyclic percentage sizes inside flex items (#1013).
//!
//! Wikipedia's Vector 2022 tab bar is a `justify-content: space-between` flex row
//! whose two auto-sized items each wrap their tabs in a `width: 100%` block. That
//! percentage is *cyclic*: its containing block is the very item whose size is
//! being measured from its content.
//!
//! * CSS Sizing 3 §5.2.1 — "if a percentage is specified for a property whose
//!   containing block size depends on the size of the box itself, the percentage
//!   is treated as `auto` for the purpose of calculating intrinsic sizes".
//! * CSS Flexbox 1 §9.2 step 3D / §9.9 — the flex base size of an `auto`-sized
//!   item is its max-content size, so a cyclic percentage inside it contributes
//!   nothing beyond the item's own content.
//!
//! When the percentage is instead resolved against the flex line's width, every
//! item claims the whole bar: `space-between` then has to shrink both items to
//! half the line and their content drifts to the middle of the page.

use super::*;

/// A 60px-wide tab.
fn tab() -> ComputedStyle {
    item_style(Length::Px(60.0), Length::Px(20.0))
}

/// Builds `<wrapper style="width:100%"><row style="justify-content:flex-end">
/// three 60px tabs</row></wrapper>` inside `parent` and returns the wrapper box id.
fn add_percentage_wrapper(
    doc: &mut Document,
    parent: NodeId,
    styles: &mut HashMap<NodeId, ComputedStyle>,
) -> NodeId {
    let mut wrapper = block_style();
    wrapper.width = Length::Percent(100.0);
    let wrapper_id = add_element(doc, parent, styles, wrapper);
    let mut row = flex_container_style(Length::Auto, Length::Auto);
    row.justify_content = JustifyContent::FlexEnd;
    let row_id = add_element(doc, wrapper_id, styles, row);
    for _ in 0..3 {
        add_element(doc, row_id, styles, tab());
    }
    wrapper_id
}

#[test]
fn auto_width_flex_item_ignores_cyclic_percentage_width() {
    // Row flex container (the tab bar): `space-between`, 800px wide.
    let (mut doc, mut styles, html) = setup();
    let mut bar = flex_container_style(Length::Px(800.0), Length::Px(40.0));
    bar.justify_content = JustifyContent::SpaceBetween;
    let bar_id = add_element(&mut doc, html, &mut styles, bar);
    let mut items = Vec::new();
    for _ in 0..2 {
        let item = add_element(
            &mut doc,
            bar_id,
            &mut styles,
            item_style(Length::Auto, Length::Auto),
        );
        let wrapper = add_percentage_wrapper(&mut doc, item, &mut styles);
        items.push((item, wrapper));
    }
    let root = layout_document(&doc, &styles, Rect::new(0.0, 0.0, 800.0, 600.0))
        .expect("layout must succeed");

    // CSS Sizing 3 §5.2.1: the item's max-content size is its tabs (3 × 60px),
    // not the 800px line the cyclic percentage would resolve against.
    let left = find_box(&root, items[0].0).dimensions.content;
    let right = find_box(&root, items[1].0).dimensions.content;
    assert!(
        (left.width - 180.0).abs() < 0.01,
        "left tab item must be content-sized (180px), got {left:?}"
    );
    assert!(
        (right.width - 180.0).abs() < 0.01,
        "right tab item must be content-sized (180px), got {right:?}"
    );
    assert_eq!(left.x, 0.0, "left item must stay at the line start");
    assert!(
        (right.x - 620.0).abs() < 0.01,
        "space-between must push the second item to the line end (620px), got {right:?}"
    );

    // The `width: 100%` wrapper resolves against the item's *used* width.
    for (item, wrapper) in &items {
        let wrapper_box = find_box(&root, *wrapper).dimensions.content;
        assert!(
            (wrapper_box.width - 180.0).abs() < 0.01,
            "percentage wrapper must match its 180px item, got {wrapper_box:?}"
        );
        assert_eq!(
            wrapper_box.x,
            find_box(&root, *item).dimensions.content.x,
            "wrapper must start at the item's content edge"
        );
    }

    // `justify-content: flex-end` inside a content-sized row has no free space,
    // so the first tab stays at the item's left edge (Chromium: x = 24 for the
    // real page, i.e. the item edge plus the tab's 8px margin).
    let first_tab = find_box(&root, find_first_tab(&root, items[0].1))
        .dimensions
        .content;
    assert_eq!(
        first_tab.x, left.x,
        "first tab must sit at the item's left edge, got {first_tab:?}"
    );
}

/// Returns the first `60px`-wide descendant of `wrapper`.
fn find_first_tab(root: &LayoutBox, wrapper: NodeId) -> NodeId {
    fn walk(node: &LayoutBox, out: &mut Option<NodeId>) {
        if out.is_some() {
            return;
        }
        if let Some(id) = node.node_id()
            && (node.dimensions.content.width - 60.0).abs() < 0.01
        {
            *out = Some(id);
            return;
        }
        for child in &node.children {
            walk(child, out);
        }
    }
    let mut found = None;
    walk(find_box(root, wrapper), &mut found);
    found.expect("the wrapper must contain a 60px tab")
}

#[test]
fn column_flex_item_cross_size_ignores_cyclic_percentage_width() {
    // The same cyclic percentage on the cross axis: a column flex container whose
    // item is not stretched (`align-items: flex-start`), so the item's width is
    // content-based (CSS Flexbox 1 §9.4 step 4, §9.5).
    let (mut doc, mut styles, html) = setup();
    let mut column = flex_container_style(Length::Px(800.0), Length::Px(200.0));
    column.flex_direction = FlexDirection::Column;
    column.align_items = AlignItems::FlexStart;
    let column_id = add_element(&mut doc, html, &mut styles, column);
    let item = add_element(
        &mut doc,
        column_id,
        &mut styles,
        item_style(Length::Auto, Length::Auto),
    );
    add_percentage_wrapper(&mut doc, item, &mut styles);
    let root = layout_document(&doc, &styles, Rect::new(0.0, 0.0, 800.0, 600.0))
        .expect("layout must succeed");

    let item_box = find_box(&root, item).dimensions.content;
    assert!(
        (item_box.width - 180.0).abs() < 0.01,
        "column item must be content-sized on the cross axis (180px), got {item_box:?}"
    );
}

#[test]
fn auto_height_flex_item_ignores_cyclic_percentage_height() {
    // Cross axis of a row container: `height: 100%` against an auto-height item is
    // cyclic too (CSS 2.2 §10.5: a percentage height against an indefinite
    // containing block height behaves as `auto`), so the item keeps its content
    // height instead of taking the 200px line.
    let (mut doc, mut styles, html) = setup();
    let mut bar = flex_container_style(Length::Px(800.0), Length::Px(200.0));
    bar.align_items = AlignItems::FlexStart;
    let bar_id = add_element(&mut doc, html, &mut styles, bar);
    let item = add_element(
        &mut doc,
        bar_id,
        &mut styles,
        item_style(Length::Auto, Length::Auto),
    );
    let mut wrapper = block_style();
    wrapper.height = Length::Percent(100.0);
    let wrapper_id = add_element(&mut doc, item, &mut styles, wrapper);
    add_element(
        &mut doc,
        wrapper_id,
        &mut styles,
        item_style(Length::Px(60.0), Length::Px(20.0)),
    );
    let root = layout_document(&doc, &styles, Rect::new(0.0, 0.0, 800.0, 600.0))
        .expect("layout must succeed");

    let item_box = find_box(&root, item).dimensions.content;
    let wrapper_box = find_box(&root, wrapper_id).dimensions.content;
    assert!(
        (item_box.height - 20.0).abs() < 0.01,
        "auto-height item must keep its 20px content height, got {item_box:?}"
    );
    assert!(
        (wrapper_box.height - 20.0).abs() < 0.01,
        "cyclic percentage height must behave as auto (20px), got {wrapper_box:?}"
    );
}
