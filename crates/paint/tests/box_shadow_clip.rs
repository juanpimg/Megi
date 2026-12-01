//! CSS Backgrounds 3 §7.1: "An outer box-shadow casts a shadow as if the border-box of
//! the element were opaque. The shadow is drawn outside the border edge only: it is
//! clipped inside the border-box."
//!
//! Live symptom: es.wikipedia.org's `.vector-page-toolbar-container { box-shadow: 0 1px
//! #c8ccd1 }` painted a solid grey rectangle over the whole 36px toolbar instead of a 1px
//! rule under it.

use megi_core::{Document, Namespace, NodeId};
use megi_css::{BoxShadow, Color, ComputedStyle, Display};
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

const SHADOW: Color = Color {
    r: 200,
    g: 204,
    b: 209,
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

fn render_shadow(box_rect: Rect, shadow: BoxShadow) -> megi_paint::Pixmap {
    let (_document, ids) = nodes();
    let mut root_style = block_style();
    root_style.background_color = Color::WHITE;
    let mut root = LayoutBox::new(BoxType::BlockNode(ids[0]), Some(root_style));
    root.dimensions.content = VIEWPORT;
    let mut style = block_style();
    style.box_shadows = vec![shadow];
    root.children.push(box_at(ids[1], style, box_rect));
    let list = build_display_list_with_images_and_backgrounds(
        &root,
        VIEWPORT,
        &ImageStore::new(),
        &BackgroundImages::new(),
    );
    rasterize_display_list(&list, 80, 60)
}

fn pixel(pixmap: &megi_paint::Pixmap, x: u32, y: u32) -> (u8, u8, u8) {
    let bytes = pixmap.to_rgba_bytes();
    let index = ((y as usize) * (pixmap.width as usize) + (x as usize)) * 4;
    (bytes[index], bytes[index + 1], bytes[index + 2])
}

#[test]
fn outer_shadow_is_clipped_inside_the_border_box() {
    let box_rect = Rect::new(10.0, 10.0, 40.0, 30.0);
    let pixmap = render_shadow(
        box_rect,
        BoxShadow {
            offset_x: 0.0,
            offset_y: 1.0,
            blur: 0.0,
            spread: 0.0,
            color: SHADOW,
            inset: false,
        },
    );
    assert_eq!(
        pixel(&pixmap, 30, 25),
        (255, 255, 255),
        "the shadow must not paint inside the border box"
    );
    assert_eq!(
        pixel(&pixmap, 30, 40),
        (200, 204, 209),
        "the shadow still paints in the 1px strip below the border box"
    );
    assert_eq!(
        pixel(&pixmap, 30, 41),
        (255, 255, 255),
        "the shadow does not reach past its own offset"
    );
}

#[test]
fn outer_shadow_with_spread_still_keeps_the_box_interior_clear() {
    let box_rect = Rect::new(20.0, 15.0, 20.0, 15.0);
    let pixmap = render_shadow(
        box_rect,
        BoxShadow {
            offset_x: 2.0,
            offset_y: 2.0,
            blur: 0.0,
            spread: 3.0,
            color: SHADOW,
            inset: false,
        },
    );
    assert_eq!(
        pixel(&pixmap, 30, 22),
        (255, 255, 255),
        "the spread shadow must not cover the element's own box"
    );
    assert_eq!(
        pixel(&pixmap, 42, 25),
        (200, 204, 209),
        "the spread shadow paints outside the border box"
    );
}
