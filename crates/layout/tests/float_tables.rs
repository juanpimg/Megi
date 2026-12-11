//! CSS 2.1 §17.4/§17.5 table sizing around floats (Wikipedia Vector figures).

use std::collections::HashMap;

use megi_core::{Attribute, Document, Namespace, NodeId};
use megi_css::{ComputedStyle, Display, Float, Length};
use megi_layout::{BoxType, LayoutBox, Rect, layout_document};

fn attr(name: &str, value: impl Into<String>) -> Attribute {
    Attribute {
        namespace: Namespace::None,
        prefix: None,
        local_name: name.into(),
        value: value.into().encode_utf16().collect(),
    }
}

fn block_style() -> ComputedStyle {
    let mut style = ComputedStyle::initial();
    style.display = Display::Block;
    style
}

fn setup() -> (Document, HashMap<NodeId, ComputedStyle>, NodeId) {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    let mut styles = HashMap::new();
    styles.insert(html, block_style());
    styles.insert(body, block_style());
    (doc, styles, body)
}

fn element(doc: &mut Document, parent: NodeId, tag: &str, attrs: Vec<Attribute>) -> NodeId {
    let id = doc.create_element(Namespace::Html, tag, attrs);
    doc.append_child(parent, id);
    id
}

fn find(root: &LayoutBox, node: NodeId) -> Option<&LayoutBox> {
    if matches!(root.box_type, BoxType::BlockNode(id) if id == node)
        || matches!(root.box_type, BoxType::Table(id) if id == node)
    {
        return Some(root);
    }
    root.children.iter().find_map(|child| find(child, node))
}

/// A right-floated `display: table` figure with a replaced child and a table caption.
///
/// The caption is a long sentence and must not size the table (CSS 2.1 §17.4); the
/// image's `width`/`height` attributes size the cell even when the bitmap is not
/// decoded. Before the fix the anonymous table cell contributed 0 to the intrinsic
/// width, the table grew to the available width, its content collapsed to 0, and the
/// stale 842px exclusion squeezed the following paragraph to ~106px (Wikipedia's
/// `#mw4Q` was 5539px tall instead of 391).
#[test]
fn a_floated_table_shrinks_to_its_cell_and_anchors_to_the_right_edge() {
    let (mut doc, mut styles, body) = setup();

    let figure = element(&mut doc, body, "figure", vec![attr("id", "figure")]);
    let mut figure_style = block_style();
    figure_style.display = Display::Table;
    figure_style.float = Float::Right;
    figure_style.margin.left = Length::Px(22.4);
    figure_style.margin.top = Length::Px(8.0);
    figure_style.margin.bottom = Length::Px(20.8);
    figure_style.border_width.left = 1.0;
    figure_style.border_width.right = 1.0;
    styles.insert(figure, figure_style);

    let anchor = element(&mut doc, figure, "a", vec![]);
    let mut anchor_style = block_style();
    anchor_style.display = Display::Block;
    styles.insert(anchor, anchor_style);

    let img = element(
        &mut doc,
        anchor,
        "img",
        vec![attr("width", "250"), attr("height", "246")],
    );
    let mut img_style = ComputedStyle::initial();
    img_style.display = Display::Inline;
    styles.insert(img, img_style);

    let caption = element(&mut doc, figure, "figcaption", vec![]);
    let mut caption_style = block_style();
    caption_style.display = Display::TableCaption;
    caption_style.font_size = 13.0;
    styles.insert(caption, caption_style);
    doc.append_text(
        caption,
        "Una ilustración de un mapa de la época con una leyenda larga que debería envolver.",
    );

    let paragraph = element(&mut doc, body, "p", vec![attr("id", "paragraph")]);
    styles.insert(paragraph, block_style());
    doc.append_text(
        paragraph,
        "Las grandes migraciones de la época significaron paradójicamente un cierre al \
         contacto de Occidente con el resto del mundo. Muy pocas noticias tenían los \
         europeos del milenio medieval, tanto los de la Europa occidental como los de la \
         Europa oriental. Las grandes migraciones de la época significaron paradójicamente \
         un cierre al contacto de Occidente con el resto del mundo.",
    );

    let tree = layout_document(&doc, &styles, Rect::new(0.0, 0.0, 948.0, 675.0)).expect("layout");
    let figure_box = find(&tree, figure).expect("figure box");
    let paragraph_box = find(&tree, paragraph).expect("paragraph box");

    let figure_width = figure_box.dimensions.content.width;
    assert!(
        (250.0..260.0).contains(&figure_width),
        "the table must shrink to the 250px image, got {figure_width}"
    );
    let margin_box = figure_box.dimensions.margin_box();
    assert!(
        (margin_box.x + margin_box.width - 948.0).abs() < 0.01,
        "a right float must hug the right edge, got x={} width={}",
        margin_box.x,
        margin_box.width
    );

    // The paragraph keeps the float's exclusion out of its line width, so the five
    // sentences need a handful of lines, never one word per line.
    let text_width = paragraph_box.dimensions.content.width;
    assert!(
        text_width > 600.0,
        "the paragraph must keep most of the line width, got {text_width}"
    );
    let line_height = paragraph_box
        .children
        .first()
        .map(|child| child.dimensions.content.height)
        .unwrap_or(26.0)
        .max(1.0);
    let lines = paragraph_box.dimensions.content.height / line_height;
    assert!(
        lines < 10.0,
        "the paragraph must not inflate to {lines} lines"
    );
}
