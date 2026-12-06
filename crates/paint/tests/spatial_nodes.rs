//! Paint emits spatial/clip node references for the simple transform and
//! overflow-clip cases, while rasterization stays pixel-identical.

use megi_css::Color;
use megi_display::DisplayItem;
use megi_layout::Rect;
use megi_paint::{build_display_list, rasterize_display_list, resolve_embedded_styles};

fn render(source: &str, width: u32, height: u32) -> megi_paint::DisplayList {
    let doc = megi_html::parse_document(source, false);
    let styles = resolve_embedded_styles(&doc);
    let viewport = Rect::new(0.0, 0.0, width as f32, height as f32);
    let measurer = megi_layout::FontTextMeasurer::bundled().expect("bundled fonts must load");
    let layout_root =
        megi_layout::layout_document_with_measurer(&doc, &styles, viewport, &measurer)
            .expect("layout must produce a root box");
    build_display_list(&layout_root, viewport)
}

#[test]
fn transform_is_emitted_as_a_spatial_node() {
    let list = render(
        "<!doctype html><html><body style=\"margin:0\">\
         <div style=\"position:relative;z-index:1;width:60px;height:20px;margin-left:100px;background:red;\
         transform-origin:0 0;transform:translate(20px, 10px)\"></div>\
         </body></html>",
        200,
        100,
    );
    let mut pushes = 0;
    let mut pops = 0;
    let mut translated = false;
    for item in list.iter() {
        match item {
            DisplayItem::PushSpatial { id } => {
                pushes += 1;
                let node = list.spatial_node(*id).expect("referenced node exists");
                translated |= node.transform[4] == 20.0 && node.transform[5] == 10.0;
            }
            DisplayItem::PopSpatial => pops += 1,
            _ => {}
        }
    }
    assert!(pushes >= 1, "one CSS transform -> one spatial node push");
    assert_eq!(pops, pushes, "balanced spatial pop");
    assert!(translated, "matrix carries origin + translate");
    assert!(!list.spatial_nodes.is_empty());
}

#[test]
fn overflow_clip_is_emitted_as_a_clip_node() {
    let list = render(
        "<!doctype html><html><body style=\"margin:0\">\
         <div style=\"position:relative;z-index:1;width:30px;height:20px;overflow:hidden;background:red\">\
         <div style=\"width:300px;height:300px;background:blue\"></div></div>\
         </body></html>",
        200,
        100,
    );
    let mut pushes = 0;
    let mut pops = 0;
    for item in list.iter() {
        match item {
            DisplayItem::PushClipNode { id } => {
                pushes += 1;
                assert!(list.clip_node(*id).is_some(), "referenced clip exists");
            }
            DisplayItem::PopClipNode => pops += 1,
            _ => {}
        }
    }
    assert!(pushes >= 1, "overflow:hidden emits a clip node reference");
    assert_eq!(pushes, pops, "balanced clip node pops");
}

#[test]
fn node_referenced_transform_paints_the_same_pixels() {
    let source = "<!doctype html><html><body style=\"margin:0\">\
         <div style=\"width:60px;height:20px;margin-left:100px;background:red;\
         transform-origin:0 0;transform:rotate(90deg)\"></div>\
         </body></html>";
    let list = render(source, 200, 100);
    let pixmap = rasterize_display_list(&list, 200, 100);
    assert_eq!(pixmap.pixel(90, 30), Color::RED, "inside the rotated box");
    assert_eq!(pixmap.pixel(130, 30), Color::WHITE, "unrotated area empty");
}
