//! CSS Overflow 3 §3: `overflow` is a shorthand of independent `overflow-x`/`overflow-y`.

use megi_core::{Document, Namespace};
use megi_css::{ComputedStyle, Overflow, resolve_document_styles};

fn computed(css: &str) -> ComputedStyle {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    doc.append_child(doc.root(), html);
    let div = doc.create_element(Namespace::Html, "div", vec![]);
    doc.append_child(html, div);
    resolve_document_styles(&doc, Some(css))
        .get(&div)
        .cloned()
        .expect("style")
}

#[test]
fn initial_axes_are_visible() {
    let style = ComputedStyle::initial();
    assert_eq!(style.overflow_x, Overflow::Visible);
    assert_eq!(style.overflow_y, Overflow::Visible);
    assert_eq!(style.overflow, Overflow::Visible);
}

#[test]
fn longhands_are_independent_and_mirror_the_inline_axis() {
    let x = computed("div { overflow-x: hidden; }");
    assert_eq!(x.overflow_x, Overflow::Hidden, "overflow-x must be kept");
    assert_eq!(x.overflow_y, Overflow::Visible, "overflow-y stays initial");
    assert_eq!(
        x.overflow,
        Overflow::Hidden,
        "overflow mirrors the inline axis"
    );

    let y = computed("div { overflow-y: auto; }");
    assert_eq!(y.overflow_x, Overflow::Visible);
    assert_eq!(y.overflow_y, Overflow::Auto);
    assert_eq!(y.overflow, Overflow::Visible);
}

#[test]
fn shorthand_expands_to_two_independent_axes() {
    let style = computed("div { overflow: hidden auto; }");
    assert_eq!(style.overflow_x, Overflow::Hidden);
    assert_eq!(style.overflow_y, Overflow::Auto);
    assert_eq!(style.overflow, Overflow::Hidden);

    // A single shorthand value applies to both axes.
    let both = computed("div { overflow: scroll; }");
    assert_eq!(both.overflow_x, Overflow::Scroll);
    assert_eq!(both.overflow_y, Overflow::Scroll);
}

#[test]
fn longhand_overrides_the_shorthand_by_specificity() {
    let style = computed("div { overflow: hidden; overflow-y: visible; }");
    assert_eq!(style.overflow_x, Overflow::Hidden);
    assert_eq!(style.overflow_y, Overflow::Visible);
}
