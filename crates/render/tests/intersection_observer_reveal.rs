//! Regression: `IntersectionObserver` must actually observe.
//!
//! github.com renders its hero blocks with inline `style="opacity:0"` and reveals
//! them from an `IntersectionObserver` callback. The runtime used to ship a JS stub
//! whose `observe()` was empty, so the callback never ran: measured at 1024x4000 the
//! band y=200..700 px rasterized with 0.00 % ink because the blocks
//! `(0,179,1024x183)`, `(0,362,1024x200)` and the cards `(0,562,300x202)` stayed
//! transparent.
//!
//! W3C Intersection Observer §2 (intersection ratio of a target against the root) and
//! §3.2 (the first observation of a target queues an entry even when nothing changed
//! since `observe()`).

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
        .join("tests/fixtures/render/intersection_observer_reveal.html");
    let url = format!(
        "file://{}",
        fixture.display().to_string().replace(' ', "%20")
    );
    let options = RenderOptions {
        viewport: Viewport::new(1024, 768).expect("viewport"),
        ..RenderOptions::default()
    };
    render_url(&url, &options).expect("render intersection observer fixture")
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
fn intersection_observer_callback_reveals_the_hero_band() {
    let out = render_fixture();
    let body = out.document.body().expect("body");
    let band_a = find_element(&out.document, "band-a");
    let band_b = find_element(&out.document, "band-b");
    let card_2 = find_element(&out.document, "card-2");
    let band_off = find_element(&out.document, "band-off");

    // (a) The callback ran, once, with one entry per observed target.
    assert_eq!(
        attribute(&out.document, body, "data-io-calls").as_deref(),
        Some("1"),
        "the IntersectionObserver callback must run once after the initial layout"
    );
    assert_eq!(
        attribute(&out.document, body, "data-io-seen").as_deref(),
        Some("6"),
        "every observed target must be reported in the first delivery"
    );
    assert_eq!(
        attribute(&out.document, body, "data-io-thresholds").as_deref(),
        Some("0"),
        "the default threshold list is [0]"
    );

    // The ratio is computed against the measured viewport, not assumed.
    for (node, label) in [(band_a, "band-a"), (band_b, "band-b"), (card_2, "card-2")] {
        assert_eq!(
            attribute(&out.document, node, "data-ratio").as_deref(),
            Some("1.00"),
            "{label} is fully inside the viewport, so its ratio is 1"
        );
        assert_eq!(
            attribute(&out.document, node, "data-intersecting").as_deref(),
            Some("true"),
            "{label} must be reported as intersecting"
        );
    }
    assert_eq!(
        attribute(&out.document, band_off, "data-ratio").as_deref(),
        Some("0.00"),
        "a block laid out outside the viewport must not intersect"
    );
    assert_eq!(
        attribute(&out.document, band_off, "data-intersecting").as_deref(),
        Some("false"),
        "a block laid out outside the viewport is not intersecting"
    );

    // (b) Ink appears in the band the stub left completely blank.
    let band_ink = ink_ratio(&out, 0, 200, 1024, 700);
    assert!(
        band_ink > 0.9,
        "the revealed hero band (y=200..700) must be painted, got {band_ink:.4} ink"
    );
    // The target the callback left hidden stays transparent: it is outside the
    // viewport, so nothing of it can reach the canvas either.
    assert_eq!(
        attribute(&out.document, band_off, "style").as_deref(),
        Some("opacity: 0;"),
        "a non-intersecting target keeps its inline opacity"
    );
}
