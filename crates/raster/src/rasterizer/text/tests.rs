//! Subpixel glyph positioning tests.

use crate::rasterizer::*;

fn render_text_at(x: f32) -> Pixmap {
    let database = crate::bundled_font_database();
    let mut pixmap = Pixmap::new(200, 24);
    pixmap.push_clip(Rect::new(0.0, 0.0, 200.0, 24.0));
    let drawn = pixmap.draw_text_shaped(
        "Hamburge",
        Rect::new(x, 0.0, 200.0, 20.0),
        Color::BLACK,
        16.0,
        "sans-serif",
        400,
        false,
        14.0,
        database,
    );
    assert!(drawn, "bundled fonts must shape the run");
    pixmap
}

#[test]
fn whole_pixel_origins_keep_the_integer_fast_path() {
    let left = render_text_at(10.0);
    let right = render_text_at(11.0);
    for y in 0..left.height as usize {
        for x in 0..left.width as usize - 1 {
            assert_eq!(
                left.pixels[y * left.width as usize + x],
                right.pixels[y * right.width as usize + x + 1],
                "pixel ({x}, {y}) must move by exactly one whole pixel, not resample"
            );
        }
    }
}

#[test]
fn fractional_origins_no_longer_snap_to_the_integer_grid() {
    assert_ne!(
        render_text_at(10.0).pixels,
        render_text_at(10.2).pixels,
        "a fifth of a pixel must shift coverage instead of rounding to 10"
    );
}
