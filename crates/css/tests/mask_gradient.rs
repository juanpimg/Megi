//! CSS Masking 1 §6.1: `mask-image` accepts gradients and the -webkit- alias.

use megi_core::{Document, Namespace};
use megi_css::resolve_document_styles;

fn computed(css: &str) -> megi_css::ComputedStyle {
    let mut doc = Document::new();
    let root = doc.root();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    doc.append_child(root, html);
    let div = doc.create_element(Namespace::Html, "div", vec![]);
    doc.append_child(html, div);
    resolve_document_styles(&doc, Some(css))[&div].clone()
}

#[test]
fn mask_image_linear_gradient_is_computed() {
    let style = computed("div { mask-image: linear-gradient(to right, transparent, black) }");
    let layer = style.background_layers.first().expect("one layer");
    assert!(layer.mask_gradient.is_some(), "gradient mask must compute");
    assert!(layer.mask_image.is_none());
}

#[test]
fn webkit_mask_gradient_is_computed() {
    let style = computed("div { -webkit-mask-image: linear-gradient(black, transparent) }");
    assert!(
        style.background_layers[0].mask_gradient.is_some(),
        "prefixed gradient mask must compute"
    );
}
