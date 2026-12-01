//! CSS 2.1 §17.5.2.2: percentage widths on table cells participate in the
//! automatic table layout. A `<td width="25%">` reserves a quarter of the table,
//! so the table has to grow until the free columns fit their content.
//!
//! Live symptom motivating this test: the legacy Google home page served to the
//! `Megi/0.1` user agent wraps its search form in
//! `<table><tr><td width="25%">&nbsp;</td><td align="center">…` and Megi
//! collapsed the percentage cell to the width of its `&nbsp;`, so the form
//! stayed 600px wide at the left edge instead of filling the page.

use super::common::*;

use megi_css::{Display, Length};

fn spacer_style() -> ComputedStyle {
    let mut style = block_style(Length::Px(0.0));
    style.display = Display::Block;
    style
}

fn sized_block(width: f32) -> ComputedStyle {
    block_style(Length::Px(width))
}

fn cell_with_percent(percent: f32) -> ComputedStyle {
    let mut style = cell_style();
    style.width = Length::Percent(percent);
    style
}

/// Builds `table > tr > td(25%) td(div 200) td(div 100)` with no border spacing.
fn percent_table(available_is_800: bool) -> (Document, HashMap<NodeId, ComputedStyle>) {
    let (mut doc, mut styles, body) = setup();
    let table = mk(&mut doc, body, "table");
    let mut table_style = table_style(Length::Auto);
    table_style.border_spacing = (0.0, 0.0);
    styles.insert(table, table_style);
    let _ = available_is_800;
    let row = mk(&mut doc, table, "tr");
    styles.insert(row, row_style());
    let spacer = mk(&mut doc, row, "td");
    styles.insert(spacer, cell_with_percent(25.0));
    for width in [200.0_f32, 100.0] {
        let cell = mk(&mut doc, row, "td");
        styles.insert(cell, cell_style());
        let inner = mk(&mut doc, cell, "div");
        styles.insert(inner, sized_block(width));
        doc.append_text(inner, "x");
    }
    let _ = spacer_style();
    (doc, styles)
}

fn table_content_width(root: &LayoutBox) -> f32 {
    fn find(box_node: &LayoutBox) -> Option<f32> {
        if matches!(box_node.box_type, BoxType::Table(_)) {
            return Some(box_node.dimensions.content.width);
        }
        box_node.children.iter().find_map(find)
    }
    find(root).expect("table box")
}

fn cell_widths(root: &LayoutBox) -> Vec<f32> {
    fn find(box_node: &LayoutBox, out: &mut Vec<f32>) {
        if matches!(box_node.box_type, BoxType::Table(_)) {
            collect(box_node, out);
            return;
        }
        for child in &box_node.children {
            find(child, out);
        }
    }
    fn collect(box_node: &LayoutBox, out: &mut Vec<f32>) {
        for child in &box_node.children {
            if matches!(child.box_type, BoxType::TableCell(_)) {
                out.push(child.dimensions.content.width);
            }
            collect(child, out);
        }
    }
    let mut out = Vec::new();
    find(root, &mut out);
    out
}

#[test]
fn percentage_cell_grows_the_auto_table() {
    let (doc, styles) = percent_table(true);
    let root = layout_tree(&doc, &styles);
    // 300px of fixed content must fill the remaining 75%: the table is 400px.
    assert!(
        (table_content_width(&root) - 400.0).abs() < 0.5,
        "auto table width must grow to 300/0.75 = 400px; got {}",
        table_content_width(&root)
    );
    let widths = cell_widths(&root);
    assert_eq!(widths.len(), 3, "three cells; got {widths:?}");
    assert!(
        (widths[0] - 100.0).abs() < 0.5,
        "the 25% cell must be a quarter of the table; got {widths:?}"
    );
}

#[test]
fn percentage_cell_is_clamped_by_the_available_width() {
    let (mut doc, mut styles, body) = setup();
    let table = mk(&mut doc, body, "table");
    let mut table_style = table_style(Length::Auto);
    table_style.border_spacing = (0.0, 0.0);
    styles.insert(table, table_style);
    let row = mk(&mut doc, table, "tr");
    styles.insert(row, row_style());
    let spacer = mk(&mut doc, row, "td");
    styles.insert(spacer, cell_with_percent(75.0));
    let cell = mk(&mut doc, row, "td");
    styles.insert(cell, cell_style());
    let inner = mk(&mut doc, cell, "div");
    styles.insert(inner, sized_block(100.0));
    doc.append_text(inner, "x");
    let root = layout_tree(&doc, &styles);
    // 100px is 25% of 400px, so the table stops at 400px, far below the 800px
    // containing block: a percentage column does not stretch an auto table.
    assert!(
        (table_content_width(&root) - 400.0).abs() < 0.5,
        "auto table width must stop at 400px; got {}",
        table_content_width(&root)
    );
}
