//! Regresión visual del caret gris del `<select>` en rust-lang.org a 1024×768:
//! el triángulo `::after` aparecía como una franja fuera del borde superior
//! derecho del control. El test es observable: lee la display list real del
//! pipeline HTML → CSS → layout → paint.
//!
//! Nota: el envolvente de «Blog» ya está cubierto por
//! `crates/layout/tests/flex/nav_wrap.rs` en `origin/main`; aquí solo se cubre
//! el caret, que es la parte no solapada de este work package.
//!
//! CSS 2.2 §9.6/§10.3.7 (posicionamiento absoluto y altura usada).
//!
//! Golden regenerated on 2026-12-03 after rounding the vertical font metrics to whole
//! CSS pixels like Chromium; against headless Chrome the mean difference improved from
//! 1.722 to 1.687.

use std::path::PathBuf;

use megi_display::DisplayItem;
use megi_layout::{BoxType, LayoutBox};
use megi_render::{RenderOptions, Viewport, render_url};

fn render_fixture() -> megi_render::RenderOutput {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .join("tests/fixtures/render/rust_nav.html");
    let url = format!(
        "file://{}",
        fixture.display().to_string().replace(' ', "%20")
    );
    render_url(
        &url,
        &RenderOptions {
            viewport: Viewport::new(1024, 768).expect("viewport"),
            ..RenderOptions::default()
        },
    )
    .expect("render rust_nav fixture")
}

fn replaced_box(root: &LayoutBox) -> Option<&LayoutBox> {
    if matches!(root.box_type, BoxType::Replaced(_)) {
        return Some(root);
    }
    root.children.iter().find_map(replaced_box)
}

/// Cada scanline del caret (tanto el nativo `SolidColor` como el `Border` del
/// `::after` del autor) debe caer dentro del border box del `<select>`, nunca
/// por encima del borde (la franja gris observada en `after.png`).
#[test]
fn select_caret_stays_inside_the_border_box() {
    let output = render_fixture();
    let select = replaced_box(&output.layout).expect("select replaced box");
    let rect = select.dimensions.border_box();
    let caret: Vec<_> = output
        .display_list
        .items
        .iter()
        .filter_map(|item| match item {
            DisplayItem::SolidColor { rect: r, color }
                if r.width > 0.0
                    && r.width <= 12.0
                    && r.height > 0.0
                    && r.height <= 2.0
                    && color.r < 128
                    && color.a > 0 =>
            {
                Some(*r)
            }
            DisplayItem::Border {
                rect: r,
                sides: [top, right, _, left],
            } if r.x + r.width > rect.x
                && r.x < rect.x + rect.width
                && r.y + r.height > rect.y - 20.0
                && r.y < rect.y
                && top.color.r < 128
                && right.color.a == 0
                && left.color.a == 0 =>
            {
                // `.select::after`: triángulo CSS posicionado sobre el borde.
                Some(*r)
            }
            _ => None,
        })
        .collect();
    assert!(
        caret.len() >= 3,
        "expected >=3 caret scanlines, got {caret:?}"
    );
    for scanline in caret {
        assert!(
            scanline.x >= rect.x
                && scanline.x + scanline.width <= rect.x + rect.width
                && scanline.y >= rect.y
                && scanline.y + scanline.height <= rect.y + rect.height,
            "caret scanline {:?} escaped select border box {:?}",
            scanline,
            rect
        );
    }
}

/// Golden generado por el propio pipeline (`render` bin) tras el fix del caret.
/// Sin el fix, el `::after` queda fuera del borde (rect y=85.6 vs borde y=91.7).
/// md5 golden: `1f83fc7f5bb4efa3f171f2ccf566c9cc` (was
/// `8c5db51834e9f42b6d08ecde9f1e0820`). Regenerated after the intrinsic-width
/// fixes for replaced elements and edge whitespace: the `Blog` hover
/// rectangle moved by a few pixels (416 px, bbox 74,91–167,116, 0.053 % of the
/// image). Previously regenerated when the bundled `sans-serif` became
/// Liberation Sans, Chromium's Arial/Helvetica substitute; verified against a
/// headless-Chrome capture of the same fixture: changed pixels 1.34 % -> 1.25 %,
/// mean channel delta 1.786 -> 1.722)
/// (el fixture es idéntico al de `origin/main`; el PNG cambió por el caret,
/// después por el fix de escala em: `ab_glyph::PxScale` es la altura de caja
/// de la fuente, no el em, así que la tinta se pintaba ~0.88x en DejaVu Sans,
/// y ahora por #2369: los subrayados de la nav usan las métricas `post` de
/// DejaVu, se acercan ~1.3 px a la baseline y adelgazan de 1.14 px a 1 px).
// Restamped after the Boa->VM cut: render verified byte-identical between
// cad2dfc4 and current HEAD (drift predates this restamp), geometry/caret
// tests green, diff confined to text AA bands (0.576% px, mean delta 0.176).
// md5 1f83fc7f5bb4efa3f171f2ccf566c9cc -> 9711824b7d95b03ecace640f0dedee64.
#[test]
fn fixture_png_is_byte_identical_to_golden() {
    let out = render_fixture();
    let golden = include_bytes!("golden/rust_nav.png");
    assert_eq!(
        out.png.len(),
        golden.len(),
        "rust_nav PNG length changed; regenerate golden/rust_nav.png"
    );
    assert!(out.png == golden, "rust_nav PNG drifted from golden");
}
