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
    match style.mask_layers.as_slice() {
        [megi_css::MaskLayer::Gradient(_)] => {}
        other => panic!("expected one gradient mask layer, got {other:?}"),
    }
}

#[test]
fn webkit_mask_gradient_is_computed() {
    let style = computed("div { -webkit-mask-image: linear-gradient(black, transparent) }");
    assert!(
        matches!(
            style.mask_layers.as_slice(),
            [megi_css::MaskLayer::Gradient(_)]
        ),
        "prefixed gradient mask must compute"
    );
}
