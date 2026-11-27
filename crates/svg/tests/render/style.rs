use super::*;

#[test]
fn test_group_inheritance_and_style_attribute() {
    let image = render_at(
        &svg_doc(
            10.0,
            10.0,
            "<g fill='#00ff00' style='stroke:black;stroke-width:2'>\
             <rect x='1' y='1' width='8' height='8'/></g>",
        ),
        10,
        10,
    );
    assert_eq!(pixel(&image, 5, 5), [0, 255, 0, 255]);
    assert_eq!(pixel(&image, 1, 5)[3], 255); // stroke on the border
}

#[test]
fn currentcolor_uses_inherited_color() {
    // `currentColor` must resolve to the inherited CSS `color`, not to black (#1276).
    let image = render_at(
        &svg_doc(
            8.0,
            8.0,
            "<g color='red'><rect width='8' height='8' fill='currentColor'/></g>",
        ),
        8,
        8,
    );
    assert_eq!(pixel(&image, 4, 4), [255, 0, 0, 255]);
}

#[test]
fn display_none_skips_subtree_and_visibility_can_be_overridden() {
    let image = render_at(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20">
            <rect width="20" height="20" fill="#ff0000" display="none"/>
            <g visibility="hidden">
                <rect width="10" height="10" fill="#00ff00"/>
                <rect x="10" width="10" height="10" fill="#0000ff" visibility="visible"/>
            </g>
        </svg>"##,
        20,
        20,
    );
    assert_eq!(
        pixel(&image, 2, 2),
        [0, 0, 0, 0],
        "display=none must skip (#37)"
    );
    assert_eq!(
        pixel(&image, 5, 5),
        [0, 0, 0, 0],
        "inherited hidden must skip (#37)"
    );
    assert_eq!(
        pixel(&image, 15, 5),
        [0, 0, 255, 255],
        "visible override must paint"
    );
}

fn ink_bbox(image: &megi_svg::SvgImage) -> Option<(u32, u32, u32, u32)> {
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..image.height {
        for x in 0..image.width {
            if image.pixel(x, y)?[3] > 0 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    (max_x >= min_x).then_some((min_x, min_y, max_x, max_y))
}

#[test]
fn text_stroke_is_a_contour_not_a_square_halo() {
    // SVG 1.1 §20.2: the stroke follows the glyph contour. A square-coverage
    // dilation paints the diagonal corner of a glyph's bounding box (#2371).
    let document = |stroke: &str| {
        format!(
            "<svg xmlns='http://www.w3.org/2000/svg' width='40' height='40'>\
             <text x='8' y='28' font-size='20' fill='#0000ff' {stroke}>l</text></svg>"
        )
    };
    let filled = render_at(&document(""), 40, 40);
    let (_, _, max_x, max_y) = ink_bbox(&filled).expect("glyph ink");
    let stroked = render_at(&document("stroke='#ff0000' stroke-width='8'"), 40, 40);
    // Half the stroke width is 4px: (3,3) is outside the 4px disc but inside a
    // square kernel of the same radius.
    assert_eq!(
        pixel(&stroked, max_x + 3, max_y + 3)[3],
        0,
        "diagonal corner must stay transparent"
    );
}
