use megi_css::{ComputedStyle, resolve_document_styles};
use megi_core::Document;
use megi_core::NodeId;
use std::collections::HashMap;

fn page(css: &str) -> (Document, NodeId, HashMap<NodeId, ComputedStyle>) {
    let mut doc = Document::new();
    let root = doc.root();
    let body = doc.create_element(megi_core::Namespace::Html, "body", vec![]);
    let div = doc.create_element(megi_core::Namespace::Html, "div", vec![]);
    doc.append_child(root, body);
    doc.append_child(body, div);
    let styles = megi_css::resolve_document_styles(&doc, Some(css));
    (doc, div, styles)
}

#[test]
fn color_scheme_parses() {
    let (_doc, target, styles) = page("div { color-scheme: dark; }");
    let style = styles.get(&target).unwrap();
    println!("color_scheme: {:?}", style.color_scheme);
    assert_eq!(style.color_scheme, megi_css::media::ColorScheme::Dark);
}

#[test]
fn color_scheme_inherits() {
    let (_doc, target, styles) = page("body { color-scheme: dark; }");
    let style = styles.get(&target).unwrap();
    println!("color_scheme (inherited): {:?}", style.color_scheme);
    assert_eq!(style.color_scheme, megi_css::media::ColorScheme::Dark);
}
