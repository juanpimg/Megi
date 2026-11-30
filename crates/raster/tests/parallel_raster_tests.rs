//! TDD & byte-identical equivalence tests for parallel band rasterization & blur (M8).

use megi_display::{
    BorderRadii, BorderSide, BorderStyle, BoxShadow, Color, DisplayItem, DisplayList,
    FilterFunction, Length, MarkerKind, MixBlendMode, Radius, Rect,
};
use megi_raster::{
    RenderConfig, bundled_font_database, rasterize_display_list, rasterize_display_list_parallel,
    rasterize_display_list_with_font_database_and_stats,
    rasterize_display_list_with_font_database_parallel,
};

fn uniform_radii(px: f32) -> BorderRadii {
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

fn build_dense_display_list(width: f32, height: f32, rows: usize) -> DisplayList {
    let mut dl = DisplayList::with_capacity(rows * 5);
    dl.push(DisplayItem::SolidColor {
        rect: Rect::new(0.0, 0.0, width, height),
        color: Color::new(255, 255, 255, 255),
    });
    for i in 0..rows {
        let y = (i as f32) * 18.0;
        let x = ((i % 4) as f32) * 260.0 + 16.0;
        let card = Rect::new(x, y, 240.0, 14.0);
        let radii = uniform_radii(4.0);
        dl.push(DisplayItem::RoundedRect {
            rect: card,
            radii,
            color: Color::new(240, 245, (i % 250) as u8, 255),
        });
        let side = BorderSide::new(1.0, BorderStyle::Solid, Color::new(100, 116, 139, 255));
        dl.push(DisplayItem::RoundedBorder {
            rect: card,
            sides: [side; 4],
            radii,
        });
        dl.push(DisplayItem::Marker {
            rect: Rect::new(x + 48.0, y + 3.0, 8.0, 8.0),
            color: Color::new(15, 23, 42, 255),
            kind: MarkerKind::Disc,
        });
        dl.push(DisplayItem::Text {
            text: format!("Row {i} alpha"),
            rect: Rect::new(x + 62.0, y + 1.0, 170.0, 12.0),
            color: Color::new(15, 23, 42, 255),
            font_size: 12.0,
            font_family: "sans-serif".to_owned(),
            font_weight: 400,
            font_italic: false,
            advance: 72.0,
            baseline: 10.0,
            letter_spacing: 0.0,
            word_spacing: 0.0,
        });
    }
    dl.push(DisplayItem::OpacityGroup {
        rect: Rect::new(20.0, 20.0, 300.0, 120.0),
        opacity: 0.75,
        items: vec![DisplayItem::SolidColor {
            rect: Rect::new(20.0, 20.0, 300.0, 120.0),
            color: Color::new(220, 38, 38, 200),
        }],
    });
    dl
}

#[test]
fn parallel_band_rasterization_is_byte_identical_across_thread_counts_and_heights() {
    let dl = build_dense_display_list(1200.0, 900.0, 160);
    let expected = rasterize_display_list(&dl, 1200, 900);
    for threads in [1usize, 2, 4, 8] {
        let actual = rasterize_display_list_parallel(&dl, 1200, 900, threads);
        assert_eq!(
            expected.pixels, actual.pixels,
            "pixel mismatch at 1200x900 for threads={threads}"
        );
    }

    // Odd viewport height with primes to catch any off-by-one band seam.
    let exp_odd = rasterize_display_list(&dl, 800, 603);
    let act_odd = rasterize_display_list_parallel(&dl, 800, 603, 7);
    assert_eq!(exp_odd.pixels, act_odd.pixels, "odd height band mismatch");
}

#[test]
fn parallel_rasterization_with_spatial_blur_effects_matches_sequential() {
    let mut dl = build_dense_display_list(800.0, 600.0, 40);
    dl.push(DisplayItem::BoxShadow {
        rect: Rect::new(40.0, 40.0, 200.0, 120.0),
        radii: uniform_radii(8.0),
        shadow: BoxShadow {
            offset_x: 4.0,
            offset_y: 6.0,
            blur: 8.0,
            spread: 2.0,
            color: Color::new(0, 0, 0, 120),
            inset: false,
        },
    });
    dl.push(DisplayItem::BackdropFilter {
        rect: Rect::new(80.0, 80.0, 320.0, 280.0),
        filters: vec![FilterFunction::Blur(6.0)],
    });
    dl.push(DisplayItem::EffectGroup {
        rect: Rect::new(120.0, 120.0, 280.0, 260.0),
        filters: vec![FilterFunction::Blur(4.0)],
        blend: MixBlendMode::Multiply,
        items: vec![DisplayItem::SolidColor {
            rect: Rect::new(120.0, 120.0, 280.0, 260.0),
            color: Color::new(59, 130, 246, 200),
        }],
    });

    let db = bundled_font_database();
    let (exp_pix, _exp_stats) = rasterize_display_list_with_font_database_and_stats(
        &dl,
        800,
        600,
        RenderConfig::default(),
        db,
    );
    let (act_pix, _act_stats) = rasterize_display_list_with_font_database_parallel(
        &dl,
        800,
        600,
        RenderConfig::default(),
        db,
        4,
    );
    assert_eq!(
        exp_pix.pixels, act_pix.pixels,
        "blur/effect rasterization must be byte-identical"
    );
}
