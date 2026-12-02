use megi_core::{Document, Namespace};
use megi_css::{Color, ComputedStyle, Display, Position};
use megi_layout::{BoxType, LayoutBox, Rect};
use megi_paint::{
    DisplayList, MAX_DISPLAY_LIST_ITEMS, MAX_STACKING_CONTEXT_DEPTH, Pixmap, build_display_list,
    png::PngRegionEncoder,
};

const CHAIN_DEPTH: usize = 20_000;
const VIEWPORT: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 800.0,
    height: 600.0,
};

fn node_ids(count: usize) -> (Document, Vec<megi_core::NodeId>) {
    let mut document = Document::new();
    let html = document.create_element(Namespace::Html, "html", vec![]);
    document.append_child(document.root(), html);
    let mut ids = Vec::with_capacity(count);
    for _ in 0..count {
        let id = document.create_element(Namespace::Html, "div", vec![]);
        document.append_child(html, id);
        ids.push(id);
    }
    (document, ids)
}

fn block_style() -> ComputedStyle {
    let mut style = ComputedStyle::initial();
    style.display = Display::Block;
    style.background_color = Color::WHITE;
    style
}

fn deep_chain(ids: &[megi_core::NodeId], depth: usize) -> LayoutBox {
    let mut current = LayoutBox::new(BoxType::BlockNode(ids[depth - 1]), Some(block_style()));
    for index in (0..depth - 1).rev() {
        let mut parent = LayoutBox::new(BoxType::BlockNode(ids[index]), Some(block_style()));
        parent.children.push(current);
        current = parent;
    }
    current
}

fn deep_inline_chain(ids: &[megi_core::NodeId], depth: usize) -> LayoutBox {
    let text = LayoutBox::new(BoxType::TextNode("deep".to_string()), Some(block_style()));
    let mut current = text;
    for index in (0..depth).rev() {
        let mut layout_box = LayoutBox::new(BoxType::InlineNode(ids[index]), Some(block_style()));
        layout_box.children.push(std::mem::replace(
            &mut current,
            LayoutBox::new(BoxType::AnonymousBlock, None),
        ));
        current = layout_box;
    }
    current
}

#[test]
fn test_display_list_truncates_at_the_documented_cap() {
    let mut list = DisplayList::new();
    let item = megi_paint::DisplayItem::SolidColor {
        rect: Rect::new(0.0, 0.0, 1.0, 1.0),
        color: Color::WHITE,
    };
    for _ in 0..=MAX_DISPLAY_LIST_ITEMS {
        list.push(item.clone());
    }
    assert_eq!(
        list.len(),
        MAX_DISPLAY_LIST_ITEMS,
        "display list must stop appending once the documented cap is reached"
    );
}

#[test]
fn test_deep_block_chain_does_not_overflow_the_stack() {
    let (_document, ids) = node_ids(CHAIN_DEPTH);
    let mut root = deep_chain(&ids, CHAIN_DEPTH);
    root.dimensions.content = Rect::new(0.0, 0.0, 800.0, 600.0);

    let display_list: DisplayList = build_display_list(&root, VIEWPORT);

    std::mem::forget(root);

    assert!(!display_list.is_empty(), "a finite chain must still paint");
}

#[test]
fn test_deep_inline_chain_does_not_overflow_the_stack() {
    let (_document, ids) = node_ids(CHAIN_DEPTH);
    let root_inline = deep_inline_chain(&ids, CHAIN_DEPTH);
    let mut root = LayoutBox::new(BoxType::BlockNode(ids[0]), Some(block_style()));
    root.dimensions.content = Rect::new(0.0, 0.0, 800.0, 600.0);
    root.children.push(root_inline);

    let display_list = build_display_list(&root, VIEWPORT);

    std::mem::forget(root);
    assert!(display_list.len() <= MAX_DISPLAY_LIST_ITEMS);
    assert!(!display_list.is_empty(), "text should still be painted");
}

#[test]
fn test_deep_stacking_context_chain_is_depth_capped() {
    let depth = MAX_STACKING_CONTEXT_DEPTH * 2;
    let (_document, ids) = node_ids(depth);
    let mut root = LayoutBox::new(BoxType::BlockNode(ids[0]), Some(block_style()));
    root.dimensions.content = Rect::new(0.0, 0.0, 800.0, 600.0);
    let mut current = LayoutBox::new(BoxType::BlockNode(ids[1]), Some(block_style()));
    current.dimensions.content = Rect::new(0.0, 0.0, 800.0, 600.0);
    for &id in &ids[2..depth] {
        let mut next = LayoutBox::new(BoxType::BlockNode(id), Some(block_style()));
        next.dimensions.content = Rect::new(0.0, 0.0, 800.0, 600.0);
        next.position = Position::Absolute;
        next.z_index = 1;
        next.establishes_stacking_context = true;
        next.children.push(std::mem::replace(
            &mut current,
            LayoutBox::new(BoxType::AnonymousBlock, None),
        ));
        current = next;
    }
    root.children.push(current);

    let display_list = build_display_list(&root, VIEWPORT);
    assert!(!display_list.is_empty());
    assert!(display_list.len() <= MAX_DISPLAY_LIST_ITEMS);
}

#[test]
fn hostile_text_size_is_clamped_before_shaping() {
    // #672: `font-size` is unbounded in CSS, and the rasterizer allocates a mask per
    // glyph. A non-finite or gigantic size must be clamped at the painter boundary
    // instead of reaching shaping.
    let (_document, ids) = node_ids(2);

    for hostile in [
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        1.0e30,
        0.0,
        -12.0,
    ] {
        let mut style = block_style();
        style.font_size = hostile;
        let mut box_ = LayoutBox::new(BoxType::TextNode("hostile".to_string()), Some(style));
        box_.dimensions.content = Rect::new(0.0, 0.0, 400.0, 200.0);
        let mut root = LayoutBox::new(BoxType::BlockNode(ids[0]), Some(block_style()));
        root.dimensions.content = Rect::new(0.0, 0.0, 800.0, 600.0);
        root.children.push(box_);

        let display_list = build_display_list(&root, VIEWPORT);
        let text_items: Vec<f32> = display_list
            .iter()
            .filter_map(|item| match item {
                megi_paint::DisplayItem::Text { font_size, .. } => Some(*font_size),
                _ => None,
            })
            .collect();

        if hostile.is_finite() && hostile > 0.0 {
            assert_eq!(
                text_items.len(),
                1,
                "hostile font size {hostile} must still produce exactly one text item"
            );
            assert_eq!(
                text_items[0], 1024.0,
                "oversized font size {hostile} must be clamped before shaping"
            );
        } else {
            assert!(
                text_items.is_empty(),
                "non-positive/non-finite font size {hostile} must not emit a text item, got {text_items:?}"
            );
        }
    }
}

#[test]
fn region_encoder_tolerates_rects_outside_the_pixmap() {
    let mut pixmap = Pixmap::new(8, 6);
    pixmap.fill_rect(Rect::new(0.0, 0.0, 8.0, 6.0), Color::WHITE);
    let mut encoder = PngRegionEncoder::new();
    let hints = [
        Rect::new(0.0, 100.0, 10.0, 10.0),
        Rect::new(-50.0, -50.0, 4.0, 4.0),
        Rect::new(0.0, 5.5, 8.0, 0.5),
        Rect::new(1000.0, 0.0, 5.0, 5.0),
        Rect::new(0.0, 0.0, 0.0, 0.0),
    ];
    let png = encoder.encode_regions(&pixmap, &hints);
    assert!(
        png.starts_with(b"\x89PNG\r\n\x1a\n"),
        "encoder must still emit a PNG"
    );

    let _ = encoder.encode_regions(&pixmap, &[Rect::new(0.0, 6.0, 8.0, 1.0)]);
}

#[test]
fn hostile_style_text_is_capped_before_the_css_parser() {
    // #662: `<style>` text descendants were concatenated with no byte cap, so one inline sheet
    // dictated peak memory before the CSS parser ever saw it.
    use megi_core::{Document, Namespace};
    use megi_paint::style::{MAX_STYLE_TEXT_BYTES, collect_style_text};

    let mut document = Document::new();
    let root = document.root();
    let style = document.create_element(Namespace::Html, "style", Vec::new());
    assert!(document.append_child(root, style));
    let text = "a{color:red}".repeat(MAX_STYLE_TEXT_BYTES / 12 + 1_000);
    let text_node = document.create_text_node(&text);
    assert!(document.append_child(style, text_node));

    let css = collect_style_text(&document);
    assert!(
        css.len() <= MAX_STYLE_TEXT_BYTES + 1,
        "collected {} bytes, cap is {MAX_STYLE_TEXT_BYTES}",
        css.len()
    );
}
