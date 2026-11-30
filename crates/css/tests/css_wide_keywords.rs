//! CSS Cascading and Inheritance 4 §7.3–§7.4: `initial`, `unset`, `inherit` and
//! the `all` shorthand.

use std::collections::HashMap;

use megi_core::{Attribute, Document, Namespace, NodeId};
use megi_css::{Color, ComputedStyle, Display, Length, resolve_document_styles};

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

/// `html > body > div.parent > div.child` with `parent_css` and `child_css`.
fn pair(parent_css: &str, child_css: &str) -> (NodeId, HashMap<NodeId, ComputedStyle>) {
    let mut doc = Document::new();
    let root = doc.root();
    let html = element(&mut doc, root, "html", &[]);
    let body = element(&mut doc, html, "body", &[]);
    let parent = element(&mut doc, body, "div", &[("id", "p")]);
    let child = element(&mut doc, parent, "div", &[("id", "c")]);
    let css = format!("#p {{ {parent_css} }} #c {{ {child_css} }}");
    let styles = resolve_document_styles(&doc, Some(&css));
    (child, styles)
}

#[test]
fn initial_on_an_inherited_property_resets_to_its_initial_value() {
    let (child, styles) = pair("color: red", "color: initial");
    assert_eq!(styles[&child].color, Color::BLACK);
}

#[test]
fn unset_inherits_inherited_properties() {
    let (child, styles) = pair("color: red", "color: unset");
    assert_eq!(styles[&child].color, rgb(255, 0, 0));
}

#[test]
fn unset_resets_non_inherited_properties_to_initial() {
    let (child, styles) = pair("", "display: block; display: unset");
    assert_eq!(styles[&child].display, Display::Inline);
}

#[test]
fn all_unset_resets_declarations_from_weaker_rules() {
    // The later `all: unset` must beat the earlier border declaration.
    let mut doc = Document::new();
    let root = doc.root();
    let html = element(&mut doc, root, "html", &[]);
    let body = element(&mut doc, html, "body", &[]);
    let button = element(&mut doc, body, "button", &[("class", "reset")]);
    let styles = resolve_document_styles(
        &doc,
        Some("button { border-top: 5px solid; color: red } button.reset { all: unset }"),
    );
    assert_eq!(
        styles[&button].border_width.top, 0.0,
        "all: unset must reset the earlier border"
    );
    assert_eq!(
        styles[&button].color,
        Color::BLACK,
        "color is inherited, so all: unset must not keep the earlier red"
    );
}

#[test]
fn all_initial_resets_inherited_and_non_inherited_properties() {
    let (child, styles) = pair("", "all: initial; width: 10px");
    assert_eq!(styles[&child].color, Color::BLACK);
    assert_eq!(styles[&child].display, Display::Inline);
    assert_eq!(styles[&child].width, Length::Px(10.0));
}
