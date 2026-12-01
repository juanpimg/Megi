//! Regression: `element.style` must write the `style` content attribute.
//!
//! The github.com landing reveals its hero from a GSAP timeline that assigns
//! `element.style.opacity = "1"`. The runtime used to expose six camel-cased accessors
//! (`color`, `backgroundColor`, `fontSize`, `width`, `height`, `display`), so the
//! assignment was inert: nothing reached the attribute, the cascade kept painting
//! `opacity: 0` and the band y=200..700 rasterized with 0.00 % ink.
//!
//! CSSOM §6.1 (`CSSStyleDeclaration`) and §6.5.1 (camel-cased attribute): a property
//! write is reflected into the `style` content attribute, which the renderer re-cascades.

#![cfg(feature = "js")]

use std::path::PathBuf;

use megi_core::{Document, NodeId};
use megi_render::{RenderOptions, RenderOutput, Viewport, render_url};

fn find_element(doc: &Document, id: &str) -> NodeId {
    let body = doc.body().expect("body");
    doc.descendants(body)
        .find(|node| {
            doc.try_node(*node)
                .and_then(|n| n.as_element())
                .is_some_and(|el| el.get_attribute("id") == Some(id))
        })
        .expect("element with id")
}

fn attribute(doc: &Document, node: NodeId, name: &str) -> Option<String> {
    doc.try_node(node)
        .and_then(|n| n.as_element())
        .and_then(|el| el.get_attribute(name))
        .map(str::to_string)
}

fn render_fixture() -> RenderOutput {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .join("tests/fixtures/render/style_declaration_reveal.html");
    let url = format!(
        "file://{}",
        fixture.display().to_string().replace(' ', "%20")
    );
    let options = RenderOptions {
        viewport: Viewport::new(1024, 768).expect("viewport"),
        ..RenderOptions::default()
    };
    render_url(&url, &options).expect("render style declaration fixture")
}

/// Fraction of pixels inside `rect` that differ from the top-left canvas pixel.
fn ink_ratio(out: &RenderOutput, x0: u32, y0: u32, x1: u32, y1: u32) -> f64 {
    let pixmap = &out.pixmap;
    let background = pixmap.pixels[0];
    let x1 = x1.min(pixmap.width);
    let y1 = y1.min(pixmap.height);
    let mut painted = 0_u64;
    let mut total = 0_u64;
    for y in y0..y1 {
        for x in x0..x1 {
            total += 1;
            if pixmap.pixels[(y * pixmap.width + x) as usize] != background {
                painted += 1;
            }
        }
    }
    if total == 0 {
        return 0.0;
    }
    painted as f64 / total as f64
}

#[test]
fn camel_cased_assignment_updates_the_reflected_attribute() {
    let out = render_fixture();
    let body = out.document.body().expect("body");
    let revealed = find_element(&out.document, "revealed");
    let kept = find_element(&out.document, "kept");

    // The camel-cased assignment reached the content attribute, in place, and the later
    // `marginTop` write appended instead of clobbering it.
    assert_eq!(
        attribute(&out.document, revealed, "style").as_deref(),
        Some("opacity: 1; margin-top: 0px;"),
        "`style.opacity = '1'` must update the reflected attribute"
    );
    assert_eq!(
        attribute(&out.document, body, "data-revealed-style").as_deref(),
        Some("opacity: 1; margin-top: 0px;")
    );
    assert_eq!(
        attribute(&out.document, body, "data-revealed-opacity").as_deref(),
        Some("1"),
        "the attribute is read back through the same accessor"
    );

    // The block no script touched keeps its original inline text and stays hidden.
    assert_eq!(
        attribute(&out.document, kept, "style").as_deref(),
        Some("opacity:0")
    );
    assert_eq!(
        attribute(&out.document, body, "data-kept-opacity").as_deref(),
        Some("0")
    );
    assert_eq!(
        attribute(&out.document, body, "data-kept-length").as_deref(),
        Some("1")
    );
}

#[test]
fn style_property_assignment_reveals_the_hero_band() {
    let out = render_fixture();
    // `#revealed` covers y=180..580 and `#kept` y=580..760: ink where the inert accessor
    // left the hero band blank, none where the block is still `opacity: 0`.
    let hero_ink = ink_ratio(&out, 0, 200, 1024, 580);
    assert!(
        hero_ink > 0.9,
        "the revealed hero band (y=200..580) must be painted, got {hero_ink:.4} ink"
    );
    let kept_ink = ink_ratio(&out, 0, 590, 1024, 760);
    assert_eq!(
        kept_ink, 0.0,
        "a block still at `opacity: 0` must not paint, got {kept_ink:.4} ink"
    );
}
