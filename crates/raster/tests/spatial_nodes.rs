//! Spatial/clip node resolution in the rasterizer.
//!
//! An item referenced through a spatial or clip node must paint exactly the
//! same pixels as the equivalent push/pop pair: the node model changes how the
//! transform/clip is expressed, never the resulting raster.

use megi_display::{ClipNode, Color, DisplayItem, DisplayList, Rect, SpatialId, SpatialNode};
use megi_raster::{Pixmap, rasterize_display_list};

fn solid(rect: Rect, color: Color) -> DisplayItem {
    DisplayItem::SolidColor { rect, color }
}

fn reference_transform(rect: Rect, matrix: [f32; 6]) -> DisplayList {
    let mut list = DisplayList::new();
    list.push(DisplayItem::PushTransform { matrix });
    list.push(solid(rect, Color::RED));
    list.push(DisplayItem::PopTransform);
    list
}

fn node_transform(rect: Rect, matrix: [f32; 6]) -> DisplayList {
    let mut list = DisplayList::new();
    let id = list
        .try_intern_spatial(SpatialNode::transform(matrix))
        .expect("node table has room");
    list.push(DisplayItem::PushSpatial { id });
    list.push(solid(rect, Color::RED));
    list.push(DisplayItem::PopSpatial);
    list
}

fn pixels(list: &DisplayList, width: u32, height: u32) -> Pixmap {
    rasterize_display_list(list, width, height)
}

#[test]
fn spatial_node_paints_the_same_pixels_as_push_transform() {
    let rect = Rect::new(0.0, 0.0, 8.0, 6.0);
    let matrix = [1.0, 0.0, 0.0, 1.0, 11.0, 4.0];
    let reference = pixels(&reference_transform(rect, matrix), 32, 24);
    let node = pixels(&node_transform(rect, matrix), 32, 24);
    assert_eq!(reference.pixels, node.pixels);
    assert_eq!(node.pixel(12, 5), Color::RED);
    assert_eq!(node.pixel(2, 2), Color::WHITE);
}

#[test]
fn scroll_offset_translates_the_referenced_contents() {
    let mut list = DisplayList::new();
    let id = list
        .try_intern_spatial(SpatialNode::scroll(7.0, 3.0))
        .expect("node table has room");
    list.push(DisplayItem::PushSpatial { id });
    list.push(solid(Rect::new(0.0, 0.0, 5.0, 5.0), Color::BLUE));
    list.push(DisplayItem::PopSpatial);

    let pixmap = pixels(&list, 24, 16);
    assert_eq!(pixmap.pixel(8, 4), Color::BLUE, "scroll offset applied");
    assert_eq!(pixmap.pixel(1, 1), Color::WHITE, "unscrolled origin empty");
    assert_eq!(pixmap.pixel(8, 9), Color::WHITE, "below the shifted box");
}

#[test]
fn nested_clip_nodes_intersect() {
    let mut list = DisplayList::new();
    let outer = list
        .try_intern_clip(ClipNode::rect(Rect::new(0.0, 0.0, 10.0, 10.0)))
        .expect("outer");
    let inner = list
        .try_intern_clip(ClipNode::rect(Rect::new(5.0, 5.0, 10.0, 10.0)))
        .expect("inner");
    list.push(DisplayItem::PushClipNode { id: outer });
    list.push(DisplayItem::PushClipNode { id: inner });
    list.push(solid(Rect::new(0.0, 0.0, 20.0, 20.0), Color::BLUE));
    list.push(DisplayItem::PopClipNode);
    list.push(DisplayItem::PopClipNode);

    let pixmap = pixels(&list, 24, 24);
    assert_eq!(pixmap.pixel(6, 6), Color::BLUE, "inside both clips");
    assert_eq!(pixmap.pixel(2, 2), Color::WHITE, "outside the inner clip");
    assert_eq!(pixmap.pixel(12, 12), Color::WHITE, "outside the outer clip");
}

#[test]
fn clip_node_under_transform_matches_push_clip() {
    let matrix = [1.0, 0.0, 0.0, 1.0, 4.0, 2.0];
    let clip = Rect::new(0.0, 0.0, 10.0, 10.0);
    let fill = Rect::new(0.0, 0.0, 20.0, 20.0);

    let mut reference = DisplayList::new();
    reference.push(DisplayItem::PushTransform { matrix });
    reference.push(DisplayItem::PushClip { rect: clip });
    reference.push(solid(fill, Color::GREEN));
    reference.push(DisplayItem::PopClip);
    reference.push(DisplayItem::PopTransform);

    let mut node = DisplayList::new();
    let spatial = node
        .try_intern_spatial(SpatialNode::transform(matrix))
        .expect("spatial");
    let clip_id = node.try_intern_clip(ClipNode::rect(clip)).expect("clip");
    node.push(DisplayItem::PushSpatial { id: spatial });
    node.push(DisplayItem::PushClipNode { id: clip_id });
    node.push(solid(fill, Color::GREEN));
    node.push(DisplayItem::PopClipNode);
    node.push(DisplayItem::PopSpatial);

    let reference = pixels(&reference, 32, 24);
    let node = pixels(&node, 32, 24);
    assert_eq!(reference.pixels, node.pixels);
}

#[test]
fn dangling_node_reference_paints_as_identity() {
    let mut list = DisplayList::new();
    list.push(DisplayItem::PushSpatial {
        id: SpatialId::from_index(99),
    });
    list.push(solid(Rect::new(1.0, 1.0, 3.0, 3.0), Color::RED));
    list.push(DisplayItem::PopSpatial);

    let pixmap = pixels(&list, 8, 8);
    assert_eq!(pixmap.pixel(2, 2), Color::RED);
}
