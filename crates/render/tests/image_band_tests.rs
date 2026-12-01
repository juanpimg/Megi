//! `<img>` references outside the viewport band are not fetched or decoded.
//!
//! A browser fetches a lazy image when it comes within a scroll margin of the viewport
//! (WHATWG HTML §4.8.4.3.6, "distance from the viewport") and anything still outside the
//! viewport cannot paint (CSS 2.2 §9.9). A single-window raster therefore only needs the
//! references whose laid-out box reaches the band around the reader: the rest keep the
//! documented `megi_paint::IMAGE_PLACEHOLDER` box and cost no round trip, which is what
//! makes a long page stop paying for images below the fold.

use std::path::{Path, PathBuf};

use megi_css::Color;
use megi_display::DisplayItem;
use megi_render::{RenderOptions, Viewport, render_url};

const WIDTH: u32 = 800;
const HEIGHT: u32 = 600;

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/render")
}

fn fixture_url(name: &str) -> String {
    format!("file://{}", fixture_dir().join(name).display())
}

fn options(load_offscreen_images: bool) -> RenderOptions {
    RenderOptions {
        viewport: Viewport::new(WIDTH, HEIGHT).expect("viewport"),
        load_offscreen_images,
        ..RenderOptions::default()
    }
}

fn count_color(pixmap: &megi_paint::Pixmap, color: Color) -> usize {
    pixmap
        .pixels
        .iter()
        .filter(|pixel| **pixel == color)
        .count()
}

/// Placeholder boxes paint inside the viewport (they are what a reader would see).
fn visible_placeholders(display_list: &megi_display::DisplayList) -> usize {
    display_list
        .items
        .iter()
        .filter(|item| match item {
            DisplayItem::SolidColor { rect, color } => {
                *color == megi_paint::IMAGE_PLACEHOLDER
                    && rect.x < WIDTH as f32
                    && rect.y < HEIGHT as f32
                    && rect.x + rect.width > 0.0
                    && rect.y + rect.height > 0.0
            }
            _ => false,
        })
        .count()
}

#[test]
fn the_default_wave_loads_only_the_images_inside_the_viewport_band() {
    let output = render_url(&fixture_url("image_band.html"), &options(false)).expect("render");
    assert_eq!(
        output.stats.images_loaded, 2,
        "on-screen and one screen below; the 4000px-down reference is past the band"
    );
    assert_eq!(output.stats.images_failed, 0, "deferring is not a failure");
    assert_eq!(
        output.stats.images_capped, 0,
        "deferring an unreachable image is not the max_images cap"
    );
    assert_eq!(
        output.stats.images_deferred, 1,
        "the 4000px-down reference is the deferred one"
    );
    assert!(
        output.stats.warnings.is_empty(),
        "deferring below-the-fold images is normal, not a warning: {:?}",
        output.stats.warnings
    );
    assert!(
        count_color(&output.pixmap, Color::BLUE) > 0,
        "the on-screen blue image is decoded"
    );
    assert_eq!(
        visible_placeholders(&output.display_list),
        0,
        "the deferred image is below the viewport, so it cannot paint a placeholder there"
    );
}

#[test]
fn load_offscreen_images_decodes_every_reference() {
    let output = render_url(&fixture_url("image_band.html"), &options(true)).expect("render");
    assert_eq!(
        output.stats.images_loaded, 3,
        "the opt-in keeps the pre-band behavior for PDF/paged routes"
    );
    assert_eq!(output.stats.images_failed, 0);
    assert_eq!(output.stats.images_deferred, 0, "nothing is deferred");
}

#[test]
fn deferring_out_of_band_images_leaves_every_visible_pixel_alone() {
    let strict = render_url(&fixture_url("image_band.html"), &options(false)).expect("render");
    let all = render_url(&fixture_url("image_band.html"), &options(true)).expect("render");
    assert_eq!(
        strict.pixmap.pixels, all.pixmap.pixels,
        "decoding images nobody can see must not change a single pixel"
    );
}
