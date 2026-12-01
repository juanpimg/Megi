//! CSS Masking 1 §6.1: `mask-image` accepts gradients, not only URLs.
#![cfg(feature = "js")]

use std::sync::atomic::{AtomicUsize, Ordering};

use megi_render::{RenderOptions, Viewport, render_url};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn render_page(html: &str) -> megi_render::RenderOutput {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("megi-mask-test-{}-{}.html", std::process::id(), id));
    std::fs::write(&path, html).expect("write fixture");
    let url = format!("file://{}", path.display());
    let options = RenderOptions {
        viewport: Viewport::new(120, 120).expect("viewport"),
        ..RenderOptions::default()
    };
    let output = render_url(&url, &options).expect("render");
    let _ = std::fs::remove_file(&path);
    output
}

fn pixel_at(output: &megi_render::RenderOutput, x: usize, y: usize) -> megi_css::Color {
    output.pixmap.pixels[y * output.pixmap.width as usize + x]
}

#[test]
fn linear_gradient_mask_fades_the_background() {
    let output = render_page(
        "<html><body style='margin:0'>\
         <div style='width:100px;height:100px;background:#ff0000;\
         mask-image: linear-gradient(to right, transparent, black);'></div>\
         </body></html>",
    );
    let left = pixel_at(&output, 5, 50);
    let right = pixel_at(&output, 95, 50);
    assert!(
        right.r > 200 && right.g < 60 && right.b < 60,
        "the opaque end of the mask must show the red background: {right:?}"
    );
    assert!(
        !(left.r > 200 && left.g < 60 && left.b < 60),
        "the transparent start of the mask must hide the background: {left:?}"
    );
}

#[test]
fn webkit_prefixed_gradient_mask_is_used() {
    let output = render_page(
        "<html><body style='margin:0'>\
         <div style='width:100px;height:100px;background:#00ff00;\
         -webkit-mask-image: linear-gradient(to right, black, transparent);'></div>\
         </body></html>",
    );
    let left = pixel_at(&output, 5, 50);
    let right = pixel_at(&output, 95, 50);
    assert!(
        left.g > 200 && left.r < 60,
        "the opaque start of the prefixed mask keeps the background: {left:?}"
    );
    assert!(
        !(right.g > 200 && right.r < 60),
        "the prefixed mask gradient must hide the transparent end: {right:?}"
    );
}

#[test]
fn multiple_gradient_mask_layers_compose_by_source_over() {
    let output = render_page(
        "<html><body style='margin:0'>\
         <div style='width:100px;height:100px;background:#ff0000;\
         mask-image: linear-gradient(to right, black, transparent),\
         linear-gradient(to right, transparent, black);'></div>\
         </body></html>",
    );
    let centre = pixel_at(&output, 50, 50);
    assert!(
        centre.r > 200,
        "the red background must stay painted: {centre:?}"
    );
    assert!(
        centre.g < 100,
        "both layers must add opacity (source-over), got {centre:?}"
    );
}
