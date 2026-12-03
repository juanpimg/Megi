//! CSS UI 4 §3: `outline` paints a ring outside the border box and never affects
//! layout. The painter emits it as a rectangular [`megi_display::DisplayItem::Border`]
//! whose rect is the border box expanded by `outline-offset + outline-width`, so a
//! negative offset shrinks the rect and draws the ring inside the border box.
//!
//! These tests rasterize a white viewport with one outlined block and inspect
//! pixels on and around the ring, which is the only way to catch an outline that
//! computes correctly but paints in the wrong place.

use megi_core::{Document, Namespace, NodeId};
use megi_css::{BorderStyle, Color, ComputedStyle, Display};
use megi_layout::{BoxType, Dimensions, EdgeSizes, LayoutBox, Rect};
use megi_paint::{
    BackgroundImages, ImageStore, build_display_list_with_images_and_backgrounds,
    rasterize_display_list,
};

const VIEWPORT: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 80.0,
    height: 60.0,
};

/// The outlined block: `x ∈ [20, 60)`, `y ∈ [20, 40)`.
const BOX: Rect = Rect {
    x: 20.0,
    y: 20.0,
    width: 40.0,
    height: 20.0,
};

const RED: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};

fn nodes() -> (Document, Vec<NodeId>) {
    let mut document = Document::new();
    let html = document.create_element(Namespace::Html, "html", vec![]);
    document.append_child(document.root(), html);
    let mut ids = Vec::new();
    for _ in 0..2 {
        let id = document.create_element(Namespace::Html, "div", vec![]);
        document.append_child(html, id);
        ids.push(id);
    }
    (document, ids)
}

fn block_style() -> ComputedStyle {
    let mut style = ComputedStyle::initial();
    style.display = Display::Block;
    style
}

fn box_at(id: NodeId, style: ComputedStyle, rect: Rect) -> LayoutBox {
    let mut layout_box = LayoutBox::new(BoxType::BlockNode(id), Some(style));
    layout_box.dimensions = Dimensions {
        content: rect,
        padding: EdgeSizes::ZERO,
        border: EdgeSizes::ZERO,
        margin: EdgeSizes::ZERO,
    };
    layout_box
}

/// Rasterizes the viewport with one block at [`BOX`] whose outline is set by
/// `configure` (leave the outline fields untouched for "no outline").
fn render(configure: impl FnOnce(&mut ComputedStyle)) -> megi_paint::Pixmap {
    let (_document, ids) = nodes();
    let mut root_style = block_style();
    root_style.background_color = Color::WHITE;
    let mut root = LayoutBox::new(BoxType::BlockNode(ids[0]), Some(root_style));
    root.dimensions.content = VIEWPORT;
    let mut style = block_style();
    configure(&mut style);
    root.children.push(box_at(ids[1], style, BOX));
    let list = build_display_list_with_images_and_backgrounds(
        &root,
        VIEWPORT,
        &ImageStore::new(),
        &BackgroundImages::new(),
    );
    rasterize_display_list(&list, 80, 60)
}

fn outline(style: &mut ComputedStyle, width: f32, offset: f32) {
    style.outline_style = BorderStyle::Solid;
    style.outline_width = width;
    style.outline_offset = offset;
    style.outline_color = RED;
}

fn pixel(pixmap: &megi_paint::Pixmap, x: u32, y: u32) -> (u8, u8, u8) {
    let bytes = pixmap.to_rgba_bytes();
    let index = ((y as usize) * (pixmap.width as usize) + (x as usize)) * 4;
    (bytes[index], bytes[index + 1], bytes[index + 2])
}

#[test]
fn outline_paints_just_outside_the_border_box() {
    let pixmap = render(|style| outline(style, 2.0, 0.0));

    // Left band: the 2px immediately left of the border box.
    assert_eq!(pixel(&pixmap, 18, 30), (255, 0, 0), "left outline band");
    assert_eq!(pixel(&pixmap, 19, 30), (255, 0, 0), "left outline band");
    assert_eq!(
        pixel(&pixmap, 17, 30),
        (255, 255, 255),
        "nothing past the ring"
    );
    // Right band.
    assert_eq!(pixel(&pixmap, 60, 30), (255, 0, 0), "right outline band");
    assert_eq!(pixel(&pixmap, 61, 30), (255, 0, 0), "right outline band");
    assert_eq!(
        pixel(&pixmap, 62, 30),
        (255, 255, 255),
        "nothing past the ring"
    );
    // Top and bottom bands.
    assert_eq!(pixel(&pixmap, 40, 18), (255, 0, 0), "top outline band");
    assert_eq!(pixel(&pixmap, 40, 40), (255, 0, 0), "bottom outline band");
    assert_eq!(
        pixel(&pixmap, 40, 17),
        (255, 255, 255),
        "nothing past the ring"
    );
    assert_eq!(
        pixel(&pixmap, 40, 42),
        (255, 255, 255),
        "nothing past the ring"
    );
    // The ring never covers the box interior.
    assert_eq!(
        pixel(&pixmap, 40, 30),
        (255, 255, 255),
        "interior untouched"
    );
    assert_eq!(
        pixel(&pixmap, 21, 21),
        (255, 255, 255),
        "interior untouched"
    );
}

#[test]
fn positive_outline_offset_leaves_a_gap() {
    // offset 3px + width 2px => the ring spans 3..5px outside the border box.
    let pixmap = render(|style| outline(style, 2.0, 3.0));
    assert_eq!(pixel(&pixmap, 15, 30), (255, 0, 0), "outer ring edge");
    assert_eq!(pixel(&pixmap, 16, 30), (255, 0, 0), "outer ring edge");
    assert_eq!(
        pixel(&pixmap, 17, 30),
        (255, 255, 255),
        "gap before the box"
    );
    assert_eq!(
        pixel(&pixmap, 19, 30),
        (255, 255, 255),
        "gap before the box"
    );
    assert_eq!(
        pixel(&pixmap, 14, 30),
        (255, 255, 255),
        "gap after the ring"
    );
    assert_eq!(
        pixel(&pixmap, 40, 30),
        (255, 255, 255),
        "interior untouched"
    );
}

#[test]
fn negative_outline_offset_draws_inside_the_border_box() {
    // offset -1px + width 2px => the ring straddles the border edge.
    let pixmap = render(|style| outline(style, 2.0, -1.0));
    assert_eq!(pixel(&pixmap, 19, 30), (255, 0, 0), "one pixel outside");
    assert_eq!(pixel(&pixmap, 20, 30), (255, 0, 0), "one pixel inside");
    assert_eq!(
        pixel(&pixmap, 21, 30),
        (255, 255, 255),
        "interior untouched"
    );
    assert_eq!(
        pixel(&pixmap, 18, 30),
        (255, 255, 255),
        "nothing outside the ring"
    );
    assert_eq!(
        pixel(&pixmap, 59, 30),
        (255, 0, 0),
        "right side, one pixel inside"
    );
    assert_eq!(
        pixel(&pixmap, 58, 30),
        (255, 255, 255),
        "right interior untouched"
    );
}

#[test]
fn outline_width_zero_paints_nothing() {
    let styled = |width| render(move |style| outline(style, width, 0.0));
    for pixmap in [styled(0.0), styled(-2.0)] {
        for (x, y) in [(18, 30), (19, 30), (40, 18), (40, 40), (60, 30)] {
            assert_eq!(
                pixel(&pixmap, x, y),
                (255, 255, 255),
                "a non-positive outline width must not paint at ({x}, {y})"
            );
        }
    }
}

#[test]
fn outline_style_none_paints_nothing() {
    // `outline-style: none` computes the width to zero, so a stray width is ignored.
    let pixmap = render(|style| {
        style.outline_style = BorderStyle::None;
        style.outline_width = 4.0;
        style.outline_color = RED;
    });
    for (x, y) in [(18, 30), (19, 30), (40, 18), (40, 40), (60, 30)] {
        assert_eq!(
            pixel(&pixmap, x, y),
            (255, 255, 255),
            "no outline should paint at ({x}, {y})"
        );
    }
}

#[test]
fn transparent_outline_color_paints_nothing() {
    let pixmap = render(|style| {
        style.outline_style = BorderStyle::Solid;
        style.outline_width = 2.0;
        style.outline_color = Color::TRANSPARENT;
    });
    assert_eq!(pixel(&pixmap, 19, 30), (255, 255, 255), "no visible ring");
}

#[test]
fn outline_does_not_change_the_layout_box() {
    // The outline is a paint-only feature: the laid-out geometry must be identical
    // with and without one (CSS UI 4 §3: "outline does not affect layout").
    let (_document, ids) = nodes();
    let mut root_style = block_style();
    root_style.background_color = Color::WHITE;
    let mut root = LayoutBox::new(BoxType::BlockNode(ids[0]), Some(root_style));
    root.dimensions.content = VIEWPORT;
    let mut style = block_style();
    outline(&mut style, 10.0, 10.0);
    root.children.push(box_at(ids[1], style, BOX));
    assert_eq!(
        root.children[0].dimensions.border_box(),
        BOX,
        "a 10px outline must not grow the border box"
    );
}
