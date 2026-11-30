//! CSS Nesting Module Level 1 §3: nested rules join the cascade as if written at
//! top level with the parent selector composed through the nesting selector (`&`).

use std::collections::HashMap;

use megi_core::{Attribute, Document, Namespace, NodeId};
use megi_css::{Color, ComputedStyle, resolve_document_styles};

fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color { r, g, b, a: 255 }
}

fn element(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let attributes = attrs
        .iter()
        .map(|(key, value)| Attribute::new(*key, *value))
        .collect();
    let node = doc.create_element(Namespace::Html, name, attributes);
    doc.append_child(parent, node);
    node
}

fn root(doc: &mut Document) -> (NodeId, NodeId) {
    let html = element(doc, doc.root(), "html", &[]);
    let body = element(doc, html, "body", &[]);
    (html, body)
}

fn page(css: &str) -> (NodeId, NodeId, NodeId, HashMap<NodeId, ComputedStyle>) {
    let mut doc = Document::new();
    let (_html, body) = root(&mut doc);
    let card = element(&mut doc, body, "div", &[("class", "card")]);
    let title = element(&mut doc, card, "span", &[("class", "title")]);
    let outside = element(&mut doc, body, "p", &[]);
    let styles = resolve_document_styles(&doc, Some(css));
    (card, title, outside, styles)
}

#[test]
fn nested_descendant_selector_is_hoisted_with_the_parent() {
    let (card, title, outside, styles) = page(".card { color: red; .title { color: green; } }");
    assert_eq!(styles[&card].color, rgb(255, 0, 0));
    assert_eq!(
        styles[&title].color,
        rgb(0, 128, 0),
        "nested rule must reach the parent's descendants"
    );
    assert_ne!(
        styles[&outside].color,
        rgb(0, 128, 0),
        "nested rule must not leak"
    );
}

#[test]
fn nesting_selector_composes_with_pseudo_classes_and_classes() {
    let (card, _title, _outside, styles) = page(".card { &:hover { color: blue; } }");
    // No pointer state: the :hover rule must not match by itself.
    assert_eq!(styles[&card].color, Color::BLACK);

    let mut doc = Document::new();
    let (_html, body) = root(&mut doc);
    let active = element(&mut doc, body, "div", &[("class", "card active")]);
    let styles = resolve_document_styles(&doc, Some(".card { &.active { color: purple; } }"));
    assert_eq!(
        styles[&active].color,
        rgb(128, 0, 128),
        "&.active must apply to .card.active"
    );
}

#[test]
fn nested_at_media_and_supports_participate_in_the_cascade() {
    let (card, _title, _outside, styles) = page(
        ".card { @media screen { background-color: yellow; } \
         @supports (display: grid) { border-top: 3px solid; } }",
    );
    assert_eq!(
        styles[&card].background_color,
        rgb(255, 255, 0),
        "nested @media declarations must apply"
    );
    assert_eq!(
        styles[&card].border_width.top, 3.0,
        "nested @supports declarations must apply"
    );
    assert_eq!(
        styles[&card].border_style.top,
        megi_css::BorderStyle::Solid,
        "nested @supports declarations must apply"
    );
}
