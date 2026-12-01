//! WHATWG HTML §15.2 (`<center>`) and CSS 2.1 §10.3.3: an auto-width table with
//! auto horizontal margins is centred in its containing block, even when a
//! `<form>` wrapper sits between the table and the centring box.
//!
//! Live symptom motivating this test: www.google.com (legacy markup served to the
//! `Megi/0.1` user agent) writes `<center><form><table>…` and the table stayed
//! pinned at x=0 once the table algorithm replaced the §10.3.3 fill width with the
//! shrink-to-fit width.

use super::common::*;

use megi_css::{Display, Length, TextAlign};

fn centered_block_style() -> ComputedStyle {
    let mut style = block_style(Length::Auto);
    style.display = Display::Block;
    style.text_align = TextAlign::Center;
    style
}

fn auto_margin_table_style() -> ComputedStyle {
    let mut style = table_style(Length::Auto);
    style.border_spacing = (0.0, 0.0);
    style.margin.left = Length::Auto;
    style.margin.right = Length::Auto;
    style
}

#[test]
fn auto_width_table_with_auto_margins_is_centred() {
    let (mut doc, mut styles, body) = setup();
    let center = mk(&mut doc, body, "center");
    styles.insert(center, centered_block_style());
    let form = mk(&mut doc, center, "form");
    styles.insert(form, block_style(Length::Auto));
    let table = mk(&mut doc, form, "table");
    styles.insert(table, auto_margin_table_style());
    let row = mk(&mut doc, table, "tr");
    styles.insert(row, row_style());
    let cell = mk(&mut doc, row, "td");
    styles.insert(cell, cell_style());
    let inner = mk(&mut doc, cell, "div");
    styles.insert(inner, block_style(Length::Px(400.0)));
    doc.append_text(inner, "x");

    let root = layout_tree(&doc, &styles);
    fn find_table(box_node: &LayoutBox) -> Option<&LayoutBox> {
        if matches!(box_node.box_type, BoxType::Table(_)) {
            return Some(box_node);
        }
        box_node.children.iter().find_map(find_table)
    }
    let table = find_table(&root).expect("table box");
    // The viewport is 800px wide and the table is 400px wide.
    assert!(
        (table.dimensions.content.x - 200.0).abs() < 0.5,
        "the auto-width table must be centred; x={}",
        table.dimensions.content.x
    );
    assert!(
        (table.dimensions.margin.left - 200.0).abs() < 0.5,
        "both auto margins must take the free space; left={}",
        table.dimensions.margin.left
    );
}

#[test]
fn specified_width_table_keeps_resolved_margins() {
    let (mut doc, mut styles, body) = setup();
    let table = mk(&mut doc, body, "table");
    let mut table_style = auto_margin_table_style();
    table_style.width = Length::Px(300.0);
    styles.insert(table, table_style);
    let row = mk(&mut doc, table, "tr");
    styles.insert(row, row_style());
    let cell = mk(&mut doc, row, "td");
    styles.insert(cell, cell_style());
    doc.append_text(cell, "x");

    let root = layout_tree(&doc, &styles);
    fn find_table(box_node: &LayoutBox) -> Option<&LayoutBox> {
        if matches!(box_node.box_type, BoxType::Table(_)) {
            return Some(box_node);
        }
        box_node.children.iter().find_map(find_table)
    }
    let table = find_table(&root).expect("table box");
    assert!(
        (table.dimensions.content.x - 250.0).abs() < 0.5,
        "a 300px table in an 800px block centres at 250; x={}",
        table.dimensions.content.x
    );
}
