//! CSS Conditional Rules 4 §3.1.1: `@supports (property: value)` is true only when
//! the value is syntactically valid for a property the UA supports.

use megi_core::{Document, Namespace};
use megi_css::{Color, resolve_document_styles};

fn applies(css_text: &str) -> bool {
    let mut doc = Document::new();
    let root = doc.root();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    doc.append_child(root, html);
    let div = doc.create_element(Namespace::Html, "div", vec![]);
    doc.append_child(html, div);
    let styles = resolve_document_styles(&doc, Some(css_text));
    styles.get(&div).is_some_and(|style| {
        style.color
            == Color {
                r: 255,
                g: 0,
                b: 0,
                a: 255,
            }
    })
}

fn probe(condition: &str) -> bool {
    applies(&format!("@supports {condition} {{ div {{ color: red }} }}"))
}

#[test]
fn invalid_length_values_are_unsupported() {
    assert!(probe("(width: bananas)") == false);
    assert!(probe("not (width: bananas)"));
    assert!(probe("(width: 10px)"));
}

#[test]
fn unsupported_grid_values_are_false() {
    assert!(!probe("(grid-template-columns: subgrid)"));
    assert!(probe("(grid-template-columns: repeat(2, 1fr))"));
}

#[test]
fn invalid_numeric_values_are_false() {
    assert!(!probe("(aspect-ratio: nonsense-flag)"));
    assert!(probe("(aspect-ratio: 16 / 9)"));
    assert!(!probe("(font-weight: chunky)"));
    assert!(probe("(font-weight: 600)"));
}

#[test]
fn valid_keyword_values_are_kept() {
    assert!(probe("(display: grid)"));
    assert!(probe("(display: bananas)") == false);
    assert!(probe("(white-space: nowrap)"));
    assert!(probe("(font-family: SomeFont)"));
}
