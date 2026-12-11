//! Regression: ink must land where layout and the display list agree, even when
//! every item of a grid spans more than one implicit row inside an
//! `overflow: hidden` wrapper (github.com `.DataMarquee`: the wrapper collapsed to
//! `height: 0`, so 541 descendant boxes inherited a zero-height clip and the whole
//! strip was culled instead of painted).
//!
//! CSS Grid Layout §11.5 (an item's size contribution is distributed across the
//! tracks it spans) + §12.5 (equal distribution among `auto` tracks); CSS 2.2
//! §11.1.1 defines the clipping region used here.

use std::path::PathBuf;

use megi_core::NodeId;
use megi_display::DisplayItem;
use megi_layout::LayoutBox;
use megi_render::{RenderOptions, RenderOutput, Viewport, render_url};

fn find_element(doc: &megi_core::Document, id: &str) -> NodeId {
    let body = doc.body().expect("body");
    doc.descendants(body)
        .find(|node| {
            doc.try_node(*node)
                .and_then(|n| n.as_element())
                .is_some_and(|el| el.get_attribute("id").as_deref() == Some(id))
        })
        .expect("element with id")
}

fn find_box(root: &LayoutBox, id: NodeId) -> Option<&LayoutBox> {
    if root.node_id() == Some(id) {
        return Some(root);
    }
    root.children.iter().find_map(|child| find_box(child, id))
}

fn render_fixture() -> RenderOutput {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .join("tests/fixtures/render/grid_span_rows_overflow.html");
    let url = format!(
        "file://{}",
        fixture.display().to_string().replace(' ', "%20")
    );
    let options = RenderOptions {
        viewport: Viewport::new(1024, 768).expect("viewport"),
        ..RenderOptions::default()
    };
    render_url(&url, &options).expect("render grid span fixture")
}

/// Ink bounding box (rows/columns whose pixel differs from the top-left canvas
/// pixel) restricted to `rect`, or `None` when nothing is painted there.
fn ink_bbox(out: &RenderOutput, rect: megi_display::Rect) -> Option<(u32, u32)> {
    let pixmap = &out.pixmap;
    let background = pixmap.pixels[0];
    let x0 = rect.x.max(0.0) as u32;
    let y0 = rect.y.max(0.0) as u32;
    let x1 = ((rect.x + rect.width) as u32).min(pixmap.width);
    let y1 = ((rect.y + rect.height) as u32).min(pixmap.height);
    let mut top: Option<u32> = None;
    let mut bottom = 0_u32;
    for y in y0..y1 {
        for x in x0..x1 {
            if pixmap.pixels[(y * pixmap.width + x) as usize] != background {
                top.get_or_insert(y);
                bottom = y;
                break;
            }
        }
    }
    top.map(|top| (top, bottom))
}

#[test]
fn spanning_grid_items_are_painted_where_layout_puts_them() {
    let out = render_fixture();
    let viewport_id = find_element(&out.document, "viewport");
    let track_id = find_element(&out.document, "track");
    let block_id = find_element(&out.document, "block-a");

    let viewport = find_box(&out.layout, viewport_id).expect("viewport box");
    let track = find_box(&out.layout, track_id).expect("track box");
    let block = find_box(&out.layout, block_id).expect("block box");

    let track_rect = track.dimensions.padding_box();
    let block_rect = block.dimensions.padding_box();
    assert!(
        track_rect.height > 20.0,
        "the grid rows spanned by every item must be sized from them, got track height {}",
        track_rect.height
    );
    assert!(
        block_rect.height > 20.0,
        "the spanning item must fill its two rows, got height {}",
        block_rect.height
    );
    assert!(
        viewport.dimensions.padding_box().height >= block_rect.height,
        "the `overflow: hidden` wrapper must wrap the grid, got {} < {}",
        viewport.dimensions.padding_box().height,
        block_rect.height
    );

    // Paint side: the block's text must exist in the display list at the layout rect.
    let painted = out
        .display_list
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Text { rect, .. } => Some(*rect),
            _ => None,
        })
        .filter(|rect| {
            rect.y >= block_rect.y
                && rect.y + rect.height <= block_rect.y + block_rect.height + 0.5
                && rect.x >= block_rect.x
                && rect.x < block_rect.x + block_rect.width
        })
        .count();
    assert!(
        painted >= 2,
        "expected the block's label and value in the display list, got {painted}"
    );

    // Raster side: ink inside the block rect starts on the block's first text row.
    let (ink_top, _) = ink_bbox(&out, block_rect).expect("the spanning item must paint ink");
    let first_text = out
        .display_list
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Text { rect, .. } if rect.y >= block_rect.y => Some(rect.y),
            _ => None,
        })
        .fold(f32::INFINITY, f32::min);
    let delta = (ink_top as f32 - first_text).abs();
    assert!(
        delta <= 6.0,
        "ink top {ink_top} must match the first display-list text y {first_text} (delta {delta})"
    );
}
