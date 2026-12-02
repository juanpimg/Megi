use megi_css::{BorderRadii, BoxShadow, Color, Length, Radius};
use megi_layout::Rect;
use megi_paint::{DisplayItem, DisplayList, rasterize_display_list};

const NESTING: usize = 2_048;

fn zero_radii() -> BorderRadii {
    let zero = Radius {
        x: Length::Px(0.0),
        y: Length::Px(0.0),
    };
    BorderRadii {
        top_left: zero,
        top_right: zero,
        bottom_right: zero,
        bottom_left: zero,
    }
}

#[test]
fn deeply_nested_rounded_groups_are_bounded() {
    let rect = Rect::new(0.0, 0.0, 64.0, 64.0);
    let mut items = Vec::with_capacity(NESTING * 2 + 1);
    for _ in 0..NESTING {
        items.push(DisplayItem::PushRoundedGroup {
            rect,
            radii: zero_radii(),
        });
    }
    items.push(DisplayItem::SolidColor {
        rect,
        color: Color::new(255, 0, 0, 255),
    });
    for _ in 0..NESTING {
        items.push(DisplayItem::PopRoundedGroup);
    }

    let pixmap = rasterize_display_list(&DisplayList { items }, 64, 64);
    let pixel = pixmap.pixels[32 * pixmap.width as usize + 32];
    assert_eq!(
        (pixel.r, pixel.g, pixel.b, pixel.a),
        (255, 0, 0, 255),
        "past the cap the contents are painted flat, not dropped"
    );
}

#[test]
fn sibling_opacity_groups_release_their_budget() {
    let mut items = Vec::new();
    for index in 0..33 {
        let rect = Rect::new(index as f32, 0.0, 1.0, 1.0);
        items.push(DisplayItem::OpacityGroup {
            rect,
            opacity: 0.5,
            items: vec![DisplayItem::SolidColor {
                rect,
                color: Color::new(255, 0, 0, 255),
            }],
        });
    }
    let pixmap = rasterize_display_list(&DisplayList { items }, 33, 1);
    for (index, pixel) in pixmap.pixels.iter().enumerate().take(33) {
        assert_eq!(
            (pixel.r, pixel.g, pixel.b),
            (255, 127, 127),
            "opacity group {index} lost its opacity (missing budget release?)"
        );
    }
}

#[test]
fn flatten_mode_keeps_embedded_opacity_content() {
    let rect = Rect::new(0.0, 0.0, 4.0, 4.0);
    let mut items = Vec::new();
    for _ in 0..33 {
        items.push(DisplayItem::PushRoundedGroup {
            rect,
            radii: zero_radii(),
        });
    }
    items.push(DisplayItem::OpacityGroup {
        rect,
        opacity: 0.5,
        items: vec![DisplayItem::SolidColor {
            rect,
            color: Color::new(255, 0, 0, 255),
        }],
    });
    for _ in 0..33 {
        items.push(DisplayItem::PopRoundedGroup);
    }

    let pixmap = rasterize_display_list(&DisplayList { items }, 8, 8);
    let pixel = pixmap.pixels[2 * 8 + 2];

    assert_eq!(
        (pixel.r, pixel.g, pixel.b),
        (255, 0, 0),
        "the flattened group dropped its embedded opacity content"
    );
}

#[test]
fn deeply_nested_opacity_and_effect_groups_stay_bounded() {
    let rect = Rect::new(0.0, 0.0, 64.0, 64.0);
    let depth = 300;

    let mut nested = DisplayItem::SolidColor {
        rect,
        color: Color::new(0, 0, 255, 255),
    };
    for _ in 0..depth {
        nested = DisplayItem::OpacityGroup {
            rect,
            opacity: 0.98,
            items: vec![nested],
        };
    }
    let pixmap = rasterize_display_list(
        &DisplayList {
            items: vec![nested],
        },
        64,
        64,
    );
    let pixel = pixmap.pixels[32 * 64 + 32];
    assert!(
        pixel.b > 0,
        "the deeply nested content must still paint (flattened past the depth cap)"
    );

    let filters = vec![megi_css::FilterFunction::Blur(0.0)];
    let mut nested_effect = DisplayItem::SolidColor {
        rect,
        color: Color::new(0, 255, 0, 255),
    };
    for _ in 0..depth {
        nested_effect = DisplayItem::EffectGroup {
            rect,
            filters: filters.clone(),
            blend: megi_css::MixBlendMode::Normal,
            items: vec![nested_effect],
        };
    }
    let pixmap = rasterize_display_list(
        &DisplayList {
            items: vec![nested_effect],
        },
        64,
        64,
    );
    assert!(
        pixmap.pixels[32 * 64 + 32].g > 0,
        "nested effect groups must still paint their content"
    );
}

#[test]
fn stacked_shadows_stay_inside_the_pass_budget() {
    let width = 1024u32;
    let height = 1024u32;
    let mut items = Vec::new();
    for _ in 0..64 {
        items.push(DisplayItem::BoxShadow {
            rect: Rect::new(0.0, 0.0, width as f32, height as f32),
            radii: zero_radii(),
            shadow: BoxShadow {
                offset_x: 0.0,
                offset_y: 0.0,
                blur: 16.0,
                spread: 0.0,
                color: Color::new(0, 0, 0, 255),
                inset: false,
            },
        });
    }
    let pixmap = rasterize_display_list(&DisplayList { items }, width, height);
    let center = pixmap.pixels[(height as usize / 2) * width as usize + width as usize / 2];
    assert!(
        center.a > 0,
        "the first shadow layers must still paint below the cap"
    );
}
