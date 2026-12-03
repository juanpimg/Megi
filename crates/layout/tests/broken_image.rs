//! Broken `<img>` layout (WHATWG HTML §4.8.4.3, "updating the image data").
//!
//! A browser renders an image it could not fetch, decode or allow as a *broken
//! image*: an inline box whose content is the `alt` text (plus a 16 px icon) or
//! nothing at all, never a replaced element with the guessed 300×150 box. The
//! `render` image stage marks the failure with `megi_layout::BROKEN_IMAGE_SIZE`,
//! and the box tree turns the element into an ordinary inline box carrying the
//! `alt` text so the surrounding line flows exactly like Chrome's.

use std::collections::HashMap;

use megi_core::{Attribute, Document, Namespace, NodeId};
use megi_css::{ComputedStyle, Display, Length};
use megi_layout::{
    BROKEN_IMAGE_SIZE, BoxType, LayoutBox, Rect, layout_document_with_replaced_sizes,
};

fn block_style() -> ComputedStyle {
    let mut style = ComputedStyle::initial();
    style.display = Display::Block;
    style.width = Length::Auto;
    style
}

/// `html > body > p > img`, with the img styled `display: inline` like the UA sheet.
fn setup(alt: Option<&str>) -> (Document, HashMap<NodeId, ComputedStyle>, NodeId) {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    let p = doc.create_element(Namespace::Html, "p", vec![]);
    let mut attributes = vec![Attribute::new("src", "missing.png")];
    if let Some(alt) = alt {
        attributes.push(Attribute::new("alt", alt));
    }
    let img = doc.create_element(Namespace::Html, "img", attributes);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    doc.append_child(body, p);
    doc.append_child(p, img);

    let mut styles = HashMap::new();
    styles.insert(html, block_style());
    styles.insert(body, block_style());
    styles.insert(p, block_style());
    let mut img_style = ComputedStyle::initial();
    img_style.display = Display::Inline;
    styles.insert(img, img_style);
    (doc, styles, img)
}

fn layout(
    doc: &Document,
    styles: &HashMap<NodeId, ComputedStyle>,
    sizes: &HashMap<NodeId, (f32, f32)>,
) -> LayoutBox {
    layout_document_with_replaced_sizes(doc, styles, Rect::new(0.0, 0.0, 800.0, 600.0), sizes)
        .expect("layout")
}

fn collect_text(root: &LayoutBox, out: &mut Vec<String>) {
    if let BoxType::TextNode(text) = &root.box_type {
        out.push(text.clone());
    }
    for child in &root.children {
        collect_text(child, out);
    }
}

fn has_replaced_box(root: &LayoutBox, id: NodeId) -> bool {
    if matches!(root.box_type, BoxType::Replaced(node) if node == id) {
        return true;
    }
    root.children
        .iter()
        .any(|child| has_replaced_box(child, id))
}

fn find_inline_box(root: &LayoutBox, id: NodeId) -> Option<&LayoutBox> {
    if matches!(root.box_type, BoxType::InlineNode(node) if node == id) {
        return Some(root);
    }
    root.children
        .iter()
        .find_map(|child| find_inline_box(child, id))
}

#[test]
fn broken_image_flows_its_alt_text_instead_of_reserving_a_box() {
    let (doc, styles, img) = setup(Some("Rust Logo"));
    let mut sizes = HashMap::new();
    sizes.insert(img, BROKEN_IMAGE_SIZE);

    let tree = layout(&doc, &styles, &sizes);
    assert!(
        !has_replaced_box(&tree, img),
        "a broken image must not keep a replaced box"
    );
    let inline = find_inline_box(&tree, img).expect("broken image is an inline box");
    // The em space reserves the 16 px broken-image icon Chrome paints before the text.
    let mut texts = Vec::new();
    collect_text(inline, &mut texts);
    assert_eq!(texts, vec!["\u{2003}Rust Logo".to_owned()]);
    assert!(
        inline.dimensions.content.width > 40.0,
        "the alt text must contribute its advance, got {}",
        inline.dimensions.content.width
    );
}

#[test]
fn empty_alt_renders_nothing() {
    let (doc, styles, img) = setup(Some(""));
    let mut sizes = HashMap::new();
    sizes.insert(img, BROKEN_IMAGE_SIZE);

    let tree = layout(&doc, &styles, &sizes);
    let inline = find_inline_box(&tree, img).expect("broken image is an inline box");
    let mut texts = Vec::new();
    collect_text(inline, &mut texts);
    assert!(texts.is_empty(), "explicit alt=\"\" paints no content");
    assert_eq!(inline.dimensions.content.width, 0.0);
}

#[test]
fn missing_alt_still_reserves_the_broken_image_icon() {
    let (doc, styles, img) = setup(None);
    let mut sizes = HashMap::new();
    sizes.insert(img, BROKEN_IMAGE_SIZE);

    let tree = layout(&doc, &styles, &sizes);
    let inline = find_inline_box(&tree, img).expect("broken image is an inline box");
    let mut texts = Vec::new();
    collect_text(inline, &mut texts);
    assert_eq!(texts, vec!["\u{2003}".to_owned()]);
    // The em space advances one em; the fallback measurer used by layout tests
    // reports half an em per character, so only require a positive advance here
    // (with real fonts the reserved width is the 16 px Chrome uses for the icon).
    assert!(
        inline.dimensions.content.width > 0.0,
        "the icon still occupies space, got {}",
        inline.dimensions.content.width
    );
}

#[test]
fn loaded_image_keeps_its_replaced_box() {
    let (doc, styles, img) = setup(Some("Rust Logo"));
    let mut sizes = HashMap::new();
    sizes.insert(img, (120.0, 80.0));

    let tree = layout(&doc, &styles, &sizes);
    assert!(
        has_replaced_box(&tree, img),
        "a loaded image stays replaced"
    );
    let mut texts = Vec::new();
    collect_text(&tree, &mut texts);
    assert!(
        texts.iter().all(|text| !text.contains("Rust Logo")),
        "the alt text must not be laid out when the image renders"
    );
}
