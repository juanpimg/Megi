use super::common::*;
use megi_css::WhiteSpace;

/// Inserts `style` for `node` (the shared helpers take the map directly).
fn st(
    doc: &mut Document,
    styles: &mut HashMap<NodeId, megi_css::ComputedStyle>,
    node: NodeId,
    style: megi_css::ComputedStyle,
) {
    let _ = doc;
    styles.insert(node, style);
}

/// Finds the laid-out box that came from `node`.
fn find_node(root: &LayoutBox, node: NodeId) -> Option<&LayoutBox> {
    if root.node_id() == Some(node) {
        return Some(root);
    }
    root.children
        .iter()
        .find_map(|child| find_node(child, node))
}

#[test]
fn test_table_cell_text_is_exposed_in_layout_tree() {
    let (mut doc, mut styles, body) = setup();
    let table = mk(&mut doc, body, "table");
    styles.insert(table, table_style(Length::Px(300.0)));
    let row = add_row(&mut doc, &mut styles, table);
    add_cell(&mut doc, &mut styles, row, "hola", None);
    add_cell(&mut doc, &mut styles, row, "mundo", None);

    let tree = layout_tree(&doc, &styles);
    let table_box = &tree.children[0].children[0];
    let row_box = table_row(table_box, 0);
    assert_eq!(row_box.children.len(), 2);
    for (cell_index, expected) in ["hola", "mundo"].iter().enumerate() {
        let cell = &row_box.children[cell_index];
        assert!(matches!(cell.box_type, BoxType::TableCell(_)));
        // The cell must expose its inline content through `LayoutBox.children`.
        let mut texts = Vec::new();
        collect_text_boxes(cell, &mut texts);
        assert_eq!(texts.len(), 1, "cell {cell_index} must expose one text box");
        assert_eq!(&texts[0].0, expected);
        // ...with geometry inside the cell content box (padding/border respected).
        assert!(
            rect_contains(cell.dimensions.content, texts[0].1),
            "text rect {:?} must lie inside cell content {:?}",
            texts[0].1,
            cell.dimensions.content
        );
        // There is a line box between the cell and the text run.
        assert!(cell.children.iter().any(|child| child.is_line_box()));
    }
}

#[test]
fn test_table_cell_text_boxes_do_not_overlap() {
    let (mut doc, mut styles, body) = setup();
    let table = mk(&mut doc, body, "table");
    styles.insert(table, table_style(Length::Px(300.0)));
    let row0 = add_row(&mut doc, &mut styles, table);
    add_cell(&mut doc, &mut styles, row0, "aa", None);
    add_cell(&mut doc, &mut styles, row0, "bb", None);
    let row1 = add_row(&mut doc, &mut styles, table);
    add_cell(&mut doc, &mut styles, row1, "cc", None);
    add_cell(&mut doc, &mut styles, row1, "dd", None);

    let tree = layout_tree(&doc, &styles);
    let table_box = &tree.children[0].children[0];
    let mut texts = Vec::new();
    collect_text_boxes(table_box, &mut texts);
    assert_eq!(texts.len(), 4, "every cell text must be in the tree");
    for first in 0..texts.len() {
        for second in (first + 1)..texts.len() {
            let a = texts[first].1;
            let b = texts[second].1;
            let x_overlap = a.x < b.x + b.width - 0.01 && b.x < a.x + a.width - 0.01;
            let y_overlap = a.y < b.y + b.height - 0.01 && b.y < a.y + a.height - 0.01;
            assert!(
                !(x_overlap && y_overlap),
                "text boxes {:?} and {:?} overlap",
                a,
                b
            );
        }
    }
}

#[test]
fn test_fixed_layout_cell_text_fits_cell_content_box() {
    let (mut doc, mut styles, body) = setup();
    let table = mk(&mut doc, body, "table");
    let mut fixed = table_style(Length::Px(200.0));
    fixed.table_layout = TableLayout::Fixed;
    styles.insert(table, fixed);
    let row = add_row(&mut doc, &mut styles, table);
    add_cell(&mut doc, &mut styles, row, "one", None);
    add_cell(&mut doc, &mut styles, row, "two", None);

    let tree = layout_tree(&doc, &styles);
    let table_box = &tree.children[0].children[0];
    let row_box = table_row(table_box, 0);
    for (cell_index, expected) in ["one", "two"].iter().enumerate() {
        let cell = &row_box.children[cell_index];
        let mut texts = Vec::new();
        collect_text_boxes(cell, &mut texts);
        assert_eq!(texts.len(), 1);
        assert_eq!(&texts[0].0, expected);
        assert!(rect_contains(cell.dimensions.content, texts[0].1));
        // Text must not spill into the next column.
        if cell_index == 0 {
            let next = &row_box.children[1];
            assert!(texts[0].1.x + texts[0].1.width <= next.dimensions.content.x + 0.01);
        }
    }
}

#[test]
fn test_border_collapse_cell_text_inside_content_box() {
    let (mut doc, mut styles, body) = setup();
    let table = mk(&mut doc, body, "table");
    let mut collapsed = table_style(Length::Px(200.0));
    collapsed.border_collapse = BorderCollapse::Collapse;
    styles.insert(table, collapsed);
    let row = add_row(&mut doc, &mut styles, table);
    let cell0 = add_cell(&mut doc, &mut styles, row, "left", None);
    let mut style0 = collapse_cell_style();
    style0.border_width.right = 4.0;
    styles.insert(cell0, style0);
    let cell1 = add_cell(&mut doc, &mut styles, row, "right", None);
    let mut style1 = collapse_cell_style();
    style1.border_width.left = 2.0;
    styles.insert(cell1, style1);

    let tree = layout_tree(&doc, &styles);
    let table_box = &tree.children[0].children[0];
    let row_box = table_row(table_box, 0);
    for cell in row_box.children.iter() {
        let mut texts = Vec::new();
        collect_text_boxes(cell, &mut texts);
        assert_eq!(texts.len(), 1, "collapsed cell must expose its text");
        assert!(
            rect_contains(cell.dimensions.content, texts[0].1),
            "collapsed-border cell text {:?} must be inside content {:?}",
            texts[0].1,
            cell.dimensions.content
        );
    }
    // Shared border resolved to max(2,4)=4 affects both cells' content origin.
    assert!((row_box.children[0].dimensions.border.right - 4.0).abs() < 0.01);
    assert!((row_box.children[1].dimensions.border.left - 4.0).abs() < 0.01);
}

/// `max-width: 0` plus `white-space: nowrap` is the DataTables idiom that turns a
/// description column into a collapsible one (iana.org's root-database table). The
/// nowrap text has a huge min/max-content width, so the cap must win or an
/// automatically sized table grows past its container (CSS 2.2 §10.4).
#[test]
fn test_cell_max_width_caps_the_column_it_contributes_to() {
    let (mut doc, mut styles, body) = setup();
    let table = mk(&mut doc, body, "table");
    styles.insert(table, table_style(Length::Auto));
    let row = add_row(&mut doc, &mut styles, table);

    let mut collapsing = cell_style();
    collapsing.max_width = Length::Px(0.0);
    collapsing.white_space = WhiteSpace::Nowrap;
    let long = "American Automobile Association, Incorporated and Friends";
    let clipped = mk(&mut doc, row, "td");
    styles.insert(clipped, collapsing);
    doc.append_text(clipped, long);
    add_cell(&mut doc, &mut styles, row, "Active", None);

    let tree = layout_tree(&doc, &styles);
    let table_box = &tree.children[0].children[0];
    let row_box = table_row(table_box, 0);
    assert!(
        table_box.dimensions.border_box().width < 200.0,
        "an auto table must not grow to the nowrap text, got {:?}",
        table_box.dimensions.border_box()
    );
    assert!(
        row_box.children[0].dimensions.border_box().width <= 20.0,
        "a max-width: 0 cell must stay at its own decoration, got {:?}",
        row_box.children[0].dimensions.border_box()
    );
}

#[test]
fn a_fixed_width_table_compresses_columns_below_their_min_content() {
    // The DatTables shape: a table narrower than its unbreakable content. Every browser
    // squeezes the columns into the declared width and clips the overflow instead of letting
    // the table grow (CSS 2.2 §17.5.2.2 leaves the choice open; all engines compress).
    let (mut doc, mut styles, body) = setup();
    let table = mk(&mut doc, body, "table");
    styles.insert(table, table_style(Length::Px(200.0)));
    let row = add_row(&mut doc, &mut styles, table);
    for _ in 0..2 {
        let mut wide = cell_style();
        wide.white_space = WhiteSpace::Nowrap;
        let cell = mk(&mut doc, row, "td");
        styles.insert(cell, wide);
        doc.append_text(cell, "unbreakable-identifier-that-does-not-fit");
    }

    let tree = layout_tree(&doc, &styles);
    let table_box = &tree.children[0].children[0];
    let row_box = table_row(table_box, 0);
    let used: f32 = row_box
        .children
        .iter()
        .map(|cell| cell.dimensions.border_box().width)
        .sum();
    assert!(
        used <= 200.0 + 0.5,
        "the columns must fit the declared table width, got {used} for {:?}",
        row_box
            .children
            .iter()
            .map(|cell| cell.dimensions.border_box().width)
            .collect::<Vec<_>>()
    );
}

#[test]
fn test_rowspan_cell_keeps_the_next_row_in_the_second_column() {
    // pjrc.com/store: a logo cell spans both rows, so the row below must skip the
    // column the span occupies instead of starting a new row at column 0.
    let (mut doc, mut styles, body) = setup();
    let table = mk(&mut doc, body, "table");
    styles.insert(table, table_style(Length::Px(1000.0)));
    let first = add_row(&mut doc, &mut styles, table);
    let logo = doc.create_element(Namespace::Html, "td", vec![Attribute::new("rowspan", "2")]);
    let mut wide = cell_style();
    wide.width = Length::Px(300.0);
    styles.insert(logo, wide);
    doc.append_child(first, logo);
    add_cell(&mut doc, &mut styles, first, "a", None);
    let second = add_row(&mut doc, &mut styles, table);
    add_cell(&mut doc, &mut styles, second, "links", None);

    let tree = layout_tree(&doc, &styles);
    let table_box = &tree.children[0].children[0];
    let logo_box = &table_row(table_box, 0).children[0];
    let links_box = &table_row(table_box, 1).children[0];
    assert!(logo_box.dimensions.border_box().height > 0.0);
    assert!(
        (links_box.dimensions.border_box().x
            - (logo_box.dimensions.border_box().x + logo_box.dimensions.border_box().width + 4.0)) // one 4px border-spacing between the two columns
            .abs()
            < 1.0,
        "the rowspanned cell occupies the first column, so the next row's cell must start after it: logo {:?} links {:?}",
        logo_box.dimensions.border_box(),
        links_box.dimensions.border_box()
    );
}

#[test]
fn test_nested_table_in_a_rowspanned_cell_takes_the_first_column() {
    // Exact shape of pjrc.com/store: the outer table spans 100%, its first cell holds a
    // 312px logo table and spans both rows, the second row carries only the cart links.
    let (mut doc, mut styles, body) = setup();
    let outer = mk(&mut doc, body, "table");
    st(
        &mut doc,
        &mut styles,
        outer,
        table_style(Length::Px(1000.0)),
    );
    let first = add_row(&mut doc, &mut styles, outer);
    let logo_cell = doc.create_element(Namespace::Html, "td", vec![Attribute::new("rowspan", "2")]);
    st(&mut doc, &mut styles, logo_cell, cell_style());
    doc.append_child(first, logo_cell);
    let inner = mk(&mut doc, logo_cell, "table");
    st(&mut doc, &mut styles, inner, table_style(Length::Px(312.0)));
    let inner_row = add_row(&mut doc, &mut styles, inner);
    add_cell(&mut doc, &mut styles, inner_row, "", None);
    add_cell(&mut doc, &mut styles, first, "", None);
    let second = add_row(&mut doc, &mut styles, outer);
    let links = add_cell(&mut doc, &mut styles, second, "links", None);

    let tree = layout_tree(&doc, &styles);
    let table_box = &tree.children[0].children[0];
    let links_box = find_node(table_box, links).expect("links cell laid out");
    let inner_box = find_node(table_box, inner).expect("inner table laid out");
    assert!(
        links_box.dimensions.border_box().x >= inner_box.dimensions.border_box().x + 300.0,
        "the links sit in the second column, after the 312px logo column: inner {:?} links {:?}",
        inner_box.dimensions.border_box(),
        links_box.dimensions.border_box()
    );
}

#[test]
fn anonymous_cells_contribute_their_replaced_child_width() {
    // CSS 2.1 §17.2.1 wraps an inline child of a table in anonymous row/cell boxes.
    // Those generated boxes must contribute intrinsic widths like real cells; before
    // the fix `intrinsic_content_widths` ignored `AnonymousTableCell`, so a floated
    // `display: table` figure with an `<img width=250>` collapsed to 0 and its
    // caption wrapped one word per line (Wikipedia Vector 2022 figures).
    let (mut doc, mut styles, body) = setup();
    let table = mk(&mut doc, body, "table");
    styles.insert(table, table_style(Length::Auto));

    let img = doc.create_element(
        Namespace::Html,
        "img",
        vec![
            Attribute {
                namespace: Namespace::None,
                prefix: None,
                local_name: "width".to_owned(),
                value: "250".encode_utf16().collect(),
            },
            Attribute {
                namespace: Namespace::None,
                prefix: None,
                local_name: "height".to_owned(),
                value: "246".encode_utf16().collect(),
            },
        ],
    );
    doc.append_child(table, img);
    let mut img_style = ComputedStyle::initial();
    img_style.display = Display::Inline;
    styles.insert(img, img_style);

    let tree = layout_tree(&doc, &styles);
    let table_box = &tree.children[0].children[0];
    assert!(
        table_box.dimensions.content.width >= 250.0,
        "anonymous cell must contribute the image width, got {}",
        table_box.dimensions.content.width
    );
}
