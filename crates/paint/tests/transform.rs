//! Paint integration for CSS 2D transforms (#1933, #1934).
//!
//! Exercises the full HTML → CSS → layout → display-list → raster pipeline and
//! checks where the red box actually lands, so a wrong transform pivot (or an
//! ignored `matrix()`) is visible as a wrong pixel position.

use megi_css::Color;
use megi_layout::Rect;
use megi_paint::{Pixmap, build_display_list, rasterize_display_list, resolve_embedded_styles};

fn render(source: &str, width: u32, height: u32) -> Pixmap {
    let doc = megi_html::parse_document(source, false);
    let styles = resolve_embedded_styles(&doc);
    let viewport = Rect::new(0.0, 0.0, width as f32, height as f32);
    let measurer = megi_layout::FontTextMeasurer::bundled().expect("bundled fonts must load");
    let layout_root =
        megi_layout::layout_document_with_measurer(&doc, &styles, viewport, &measurer)
            .expect("layout must produce a root box");
    let display_list = build_display_list(&layout_root, viewport);
    rasterize_display_list(&display_list, width, height)
}

#[test]
fn rotate_about_top_left_moves_the_painted_box() {
    let pixmap = render(
        "<!doctype html><html><body style=\"margin:0\">\
         <div style=\"width:60px;height:20px;margin-left:100px;background:red;\
         transform-origin:0 0;transform:rotate(90deg)\"></div>\
         </body></html>",
        200,
        100,
    );
    // A 60×20 box rotated 90° about its top-left (100,0) has AABB (80,0,20,60).
    assert_eq!(pixmap.pixel(90, 30), Color::RED, "inside the rotated box");
    assert_eq!(
        pixmap.pixel(130, 30),
        Color::WHITE,
        "the original horizontal box area must be empty"
    );
    assert_eq!(pixmap.pixel(90, 70), Color::WHITE, "below the rotated box");
}

#[test]
fn matrix_translate_shifts_the_painted_box() {
    let pixmap = render(
        "<!doctype html><html><body style=\"margin:0\">\
         <div style=\"width:60px;height:20px;background:red;\
         transform:matrix(1,0,0,1,20,0)\"></div>\
         </body></html>",
        200,
        100,
    );
    assert_eq!(pixmap.pixel(30, 10), Color::RED, "shifted by matrix's e=20");
    assert_eq!(
        pixmap.pixel(10, 10),
        Color::WHITE,
        "the untransformed box area must be empty"
    );
}

// The four cases below moved here from `crates/layout/tests/transform.rs` when
// a81835fd took the transform out of the layout geometry and into
// `DisplayItem::PushTransform`. They keep the original intent (#1539, #1934,
// #2322) but assert pixels instead of the layout box's content rectangle,
// because layout no longer mutates geometry for transforms.

#[test]
fn translate_moves_the_painted_box() {
    let pixmap = render(
        "<!doctype html><html><body style=\"margin:0\">\
         <div style=\"width:100px;height:50px;background:red;\
         transform:translate(50px, 20px)\"></div>\
         </body></html>",
        300,
        200,
    );
    assert_eq!(pixmap.pixel(60, 30), Color::RED, "inside the shifted box");
    assert_eq!(
        pixmap.pixel(10, 10),
        Color::WHITE,
        "the untransformed origin must be empty"
    );
}

#[test]
fn no_transform_keeps_the_box_in_normal_flow() {
    let pixmap = render(
        "<!doctype html><html><body style=\"margin:0\">\
         <div style=\"width:100px;height:50px;background:red\"></div>\
         </body></html>",
        300,
        200,
    );
    assert_eq!(pixmap.pixel(10, 10), Color::RED, "box paints at the origin");
}

#[test]
fn default_transform_origin_is_the_painted_box_center() {
    let pixmap = render(
        "<!doctype html><html><body style=\"margin:0\">\
         <div style=\"width:60px;height:20px;margin-left:100px;background:red;\
         transform:rotate(90deg)\"></div>\
         </body></html>",
        400,
        200,
    );
    // 50% 50% of the border box is (130,10); the rotated AABB is (120,-20,20,60),
    // so the visible part is x 120-140, y 0-40.
    assert_eq!(pixmap.pixel(130, 20), Color::RED, "inside the rotated box");
    assert_eq!(
        pixmap.pixel(110, 20),
        Color::WHITE,
        "left of the rotated box, where the unrotated box used to start"
    );
}

// #2322: translate() percentages resolve against the border box, so the classic
// centring idiom moves an absolutely positioned box by half its own size.
#[test]
fn percentage_translate_centres_an_absolutely_positioned_box() {
    let pixmap = render(
        "<!doctype html><html><body style=\"margin:0\">\
         <div style=\"position:absolute;left:50%;top:50%;width:100px;height:50px;\
         background:red;transform:translate(-50%, -50%)\"></div>\
         </body></html>",
        800,
        600,
    );
    // left/top 50% put the box at (400,300); the transform moves it to (350,275).
    assert_eq!(pixmap.pixel(360, 280), Color::RED, "inside the centred box");
    assert_eq!(
        pixmap.pixel(410, 310),
        Color::WHITE,
        "the untransformed position must be empty"
    );
}
