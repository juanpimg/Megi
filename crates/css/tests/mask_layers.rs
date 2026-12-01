//! CSS Masking 1 §6.1: `mask-image` accepts a comma-separated `<image>#` list.
//!
//! Each layer is either a `url()` image (decoded by the render crate) or a
//! gradient (rasterized by the painter); the computed layer list preserves the
//! authored order and the standard property wins over the `-webkit-` alias.

use megi_core::{Document, Namespace};
use megi_css::{MaskLayer, resolve_document_styles};

fn computed(css: &str) -> megi_css::ComputedStyle {
    let mut doc = Document::new();
    let root = doc.root();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    doc.append_child(root, html);
    let div = doc.create_element(Namespace::Html, "div", vec![]);
    doc.append_child(html, div);
    resolve_document_styles(&doc, Some(css))[&div].clone()
}

fn images(style: &megi_css::ComputedStyle) -> Vec<&str> {
    style
        .mask_layers
        .iter()
        .filter_map(|layer| match layer {
            MaskLayer::Image(url) => Some(url.as_str()),
            MaskLayer::Gradient(_) => None,
        })
        .collect()
}

#[test]
fn multiple_layers_keep_order_and_kind() {
    let style = computed(
        "div { mask-image: url(a.svg), linear-gradient(to right, transparent, black), url(b.png) }",
    );
    assert_eq!(style.mask_layers.len(), 3, "all three layers must compute");
    assert!(matches!(&style.mask_layers[0], MaskLayer::Image(url) if url == "a.svg"));
    assert!(matches!(&style.mask_layers[1], MaskLayer::Gradient(_)));
    assert!(matches!(&style.mask_layers[2], MaskLayer::Image(url) if url == "b.png"));
}

#[test]
fn gradient_layers_keep_their_direction() {
    let style = computed(
        "div { mask-image: linear-gradient(to right, transparent, black), linear-gradient(to bottom, black, transparent) }",
    );
    assert_eq!(style.mask_layers.len(), 2);
    match (&style.mask_layers[0], &style.mask_layers[1]) {
        (MaskLayer::Gradient(first), MaskLayer::Gradient(second)) => {
            assert_ne!(
                first.kind, second.kind,
                "both layers must keep their own gradient"
            );
        }
        other => panic!("expected two gradient layers, got {other:?}"),
    }
}

#[test]
fn unsupported_layers_are_dropped() {
    let style = computed("div { mask-image: url(a.svg), nonsense, 42px }");
    assert_eq!(
        images(&style),
        vec!["a.svg"],
        "invalid components are dropped"
    );
}

#[test]
fn none_computes_to_no_layers() {
    let style = computed("div { mask-image: none }");
    assert!(style.mask_layers.is_empty());
}

#[test]
fn prefixed_alias_lists_are_parsed() {
    let style = computed("div { -webkit-mask-image: url(a.svg), url(b.svg) }");
    assert_eq!(images(&style), vec!["a.svg", "b.svg"]);
}

#[test]
fn standard_property_wins_over_the_prefixed_list() {
    let style =
        computed("div { -webkit-mask-image: url(a.svg); mask-image: url(b.svg), url(c.svg) }");
    assert_eq!(images(&style), vec!["b.svg", "c.svg"]);
}
