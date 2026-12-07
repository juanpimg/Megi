//! Shared fixture and helpers for the tile-damage integration test.

use std::sync::Arc;

use megi_display::{
    BorderRadii, BorderSide, BorderStyle, BoxShadow, ClipNode, Color, DisplayItem, DisplayList,
    FilterFunction, Gradient, GradientKind, GradientStop, InterpolationSpace, Length, MarkerKind,
    MixBlendMode, Radius, Rect, RgbaImage, SpatialNode, TextMaskRun,
};
use megi_raster::{Pixmap, TileCache, rasterize_display_list, rasterize_with_tiles};

pub const CANVAS_W: u32 = 700;
pub const CANVAS_H: u32 = 520;

fn radii(px: f32) -> BorderRadii {
    let r = Radius {
        x: Length::Px(px),
        y: Length::Px(px),
    };
    BorderRadii {
        top_left: r,
        top_right: r,
        bottom_right: r,
        bottom_left: r,
    }
}

pub fn text(value: &str, rect: Rect) -> DisplayItem {
    DisplayItem::Text {
        text: value.to_owned(),
        rect,
        color: Color::new(15, 23, 42, 255),
        font_size: 14.0,
        font_family: "sans-serif".to_owned(),
        font_weight: 400,
        font_italic: false,
        advance: rect.width / value.chars().count().max(1) as f32,
        baseline: 13.0,
        letter_spacing: 0.0,
        word_spacing: 0.0,
    }
}

pub fn solid(rect: Rect, color: Color) -> DisplayItem {
    DisplayItem::SolidColor { rect, color }
}

/// A display list that exercises every paint family: rectangles, rounded
/// corners, borders, text, markers, gradients, images, shadows, opacity and
/// effect groups, backdrop filters, transforms, spatial/clip nodes and the
/// flat offscreen groups (rounded, text-mask, mask).
pub fn rich_list() -> DisplayList {
    let mut dl = DisplayList::new();
    dl.push(solid(
        Rect::new(0.0, 0.0, CANVAS_W as f32, CANVAS_H as f32),
        Color::WHITE,
    ));
    // Small box fully inside tile 0: the invalidation probe.
    dl.push(solid(Rect::new(10.0, 10.0, 20.0, 20.0), Color::RED));
    dl.push(DisplayItem::RoundedRect {
        rect: Rect::new(100.0, 20.0, 120.0, 60.0),
        radii: radii(8.0),
        color: Color::new(30, 90, 200, 255),
    });
    dl.push(DisplayItem::Border {
        rect: Rect::new(240.0, 30.0, 60.0, 40.0),
        sides: [BorderSide::new(2.0, BorderStyle::Solid, Color::GREEN); 4],
    });
    dl.push(text(
        "tile damage tracking",
        Rect::new(12.0, 80.0, 220.0, 18.0),
    ));
    // Spans the x = TILE_WIDTH boundary.
    dl.push(text(
        "boundary spanning run",
        Rect::new(220.0, 96.0, 120.0, 18.0),
    ));
    dl.push(DisplayItem::Marker {
        rect: Rect::new(300.0, 8.0, 8.0, 8.0),
        color: Color::BLUE,
        kind: MarkerKind::Disc,
    });
    dl.push(DisplayItem::Gradient {
        rect: Rect::new(20.0, 140.0, 100.0, 50.0),
        gradient: Arc::new(Gradient {
            kind: GradientKind::Linear(Default::default()),
            repeating: false,
            stops: vec![
                GradientStop {
                    color: Color::RED,
                    position: None,
                },
                GradientStop {
                    color: Color::BLUE,
                    position: None,
                },
            ],
            hints: Vec::new(),
            interpolation: InterpolationSpace::Srgb,
        }),
    });
    let image = RgbaImage::new(
        2,
        2,
        vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
        ],
    )
    .expect("rgba length");
    dl.push(DisplayItem::Image {
        rect: Rect::new(140.0, 140.0, 40.0, 40.0),
        image: Arc::new(image),
    });
    dl.push(DisplayItem::BoxShadow {
        rect: Rect::new(320.0, 120.0, 80.0, 40.0),
        radii: radii(6.0),
        shadow: BoxShadow {
            offset_x: 3.0,
            offset_y: 4.0,
            blur: 6.0,
            spread: 2.0,
            color: Color::new(0, 0, 0, 120),
            inset: false,
        },
    });
    dl.push(DisplayItem::TextShadow {
        text: "shadowed".to_owned(),
        rect: Rect::new(30.0, 200.0, 80.0, 16.0),
        color: Color::new(0, 0, 0, 90),
        font_size: 12.0,
        font_family: "sans-serif".to_owned(),
        font_weight: 400,
        font_italic: false,
        advance: 50.0,
        baseline: 11.0,
        offset_x: 2.0,
        offset_y: 2.0,
        blur: 3.0,
    });
    dl.push(DisplayItem::OpacityGroup {
        rect: Rect::new(30.0, 235.0, 120.0, 70.0),
        opacity: 0.6,
        items: vec![
            solid(
                Rect::new(30.0, 235.0, 120.0, 70.0),
                Color::new(220, 38, 38, 255),
            ),
            text("group", Rect::new(40.0, 250.0, 60.0, 16.0)),
        ],
    });
    dl.push(DisplayItem::EffectGroup {
        rect: Rect::new(200.0, 240.0, 90.0, 60.0),
        filters: vec![FilterFunction::Blur(2.0)],
        blend: MixBlendMode::Normal,
        items: vec![solid(
            Rect::new(200.0, 240.0, 90.0, 60.0),
            Color::new(59, 130, 246, 200),
        )],
    });
    dl.push(DisplayItem::BackdropFilter {
        rect: Rect::new(330.0, 240.0, 80.0, 50.0),
        filters: vec![FilterFunction::Blur(3.0)],
    });
    dl.push(DisplayItem::PushTransform {
        matrix: [1.0, 0.0, 0.0, 1.0, 40.0, 10.0],
    });
    dl.push(solid(
        Rect::new(400.0, 280.0, 30.0, 20.0),
        Color::new(16, 185, 129, 255),
    ));
    dl.push(DisplayItem::PopTransform);
    let spatial = dl
        .try_intern_spatial(SpatialNode::transform([1.0, 0.0, 0.0, 1.0, -20.0, 5.0]))
        .expect("spatial node table has room");
    dl.push(DisplayItem::PushSpatial { id: spatial });
    dl.push(solid(
        Rect::new(450.0, 300.0, 40.0, 20.0),
        Color::new(245, 158, 11, 255),
    ));
    dl.push(DisplayItem::PopSpatial);
    let clip = dl
        .try_intern_clip(ClipNode::rect(Rect::new(100.0, 320.0, 120.0, 60.0)))
        .expect("clip node table has room");
    dl.push(DisplayItem::PushClipNode { id: clip });
    dl.push(solid(
        Rect::new(80.0, 300.0, 200.0, 100.0),
        Color::new(139, 92, 246, 255),
    ));
    dl.push(DisplayItem::PopClipNode);
    dl.push(DisplayItem::PushRoundedGroup {
        rect: Rect::new(300.0, 330.0, 100.0, 60.0),
        radii: radii(10.0),
    });
    dl.push(solid(
        Rect::new(300.0, 330.0, 100.0, 60.0),
        Color::new(14, 165, 233, 255),
    ));
    dl.push(DisplayItem::PopRoundedGroup);
    let runs = Arc::new(vec![TextMaskRun {
        text: "mask".to_owned(),
        rect: Rect::new(420.0, 330.0, 60.0, 18.0),
        font_size: 14.0,
        font_family: "sans-serif".to_owned(),
        font_weight: 700,
        font_italic: false,
        advance: 40.0,
        baseline: 13.0,
    }]);
    dl.push(DisplayItem::PushTextMaskGroup {
        rect: Rect::new(420.0, 330.0, 60.0, 18.0),
        runs,
    });
    dl.push(solid(Rect::new(420.0, 330.0, 60.0, 18.0), Color::RED));
    dl.push(DisplayItem::PopTextMaskGroup);
    let mask = RgbaImage::new(2, 2, vec![255; 16]).expect("rgba length");
    dl.push(DisplayItem::PushMaskGroup {
        rect: Rect::new(500.0, 330.0, 60.0, 18.0),
        mask: Arc::new(mask),
    });
    dl.push(solid(Rect::new(500.0, 330.0, 60.0, 18.0), Color::BLUE));
    dl.push(DisplayItem::PopMaskGroup);
    dl
}

pub fn assert_tiles_match_reference(list: &DisplayList, width: u32, height: u32) -> Pixmap {
    let reference = rasterize_display_list(list, width, height);
    let mut cache = TileCache::new(8 * 1024 * 1024);
    let tiled = rasterize_with_tiles(list, width, height, &mut cache);
    assert_eq!(reference.width, tiled.width, "width");
    assert_eq!(reference.height, tiled.height, "height");
    if let Some(index) = reference
        .pixels
        .iter()
        .zip(&tiled.pixels)
        .position(|(a, b)| a != b)
    {
        let x = index as u32 % width;
        let y = index as u32 / width;
        panic!(
            "tile composite != full raster at ({x}, {y}) for {width}x{height}: reference={:?} tiled={:?}",
            reference.pixel(x, y),
            tiled.pixel(x, y)
        );
    }
    tiled
}
