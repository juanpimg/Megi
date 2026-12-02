//! `<tspan>` positioning (SVG 1.1 §10.4): absolute `x`/`y`, relative `dx`/`dy`
//! and per-glyph value lists.
//!
//! `<tspan>` elements without positioning attributes must leave the painted
//! pixels byte-identical (they only split the text run).

use megi_svg::{SvgImage, SvgOptions, render_svg};

const STYLE: &str = "font-family='sans-serif' font-size='30' fill='#000000'";

fn render(body: &str) -> SvgImage {
    let source =
        format!("<svg xmlns='http://www.w3.org/2000/svg' width='200' height='80'>{body}</svg>");
    render_svg(
        source.as_bytes(),
        &SvgOptions {
            width: Some(200),
            height: Some(80),
        },
    )
    .expect("valid SVG")
}

fn text(inner: &str) -> String {
    format!("<text x='5' y='55' {STYLE}>{inner}</text>")
}

fn ink_bounds(image: &SvgImage) -> Option<(u32, u32, u32, u32)> {
    let mut min_x = u32::MAX;
    let mut min_y = u32::MAX;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    for y in 0..image.height {
        for x in 0..image.width {
            if let Some([r, g, b, a]) = image.pixel(x, y)
                && a > 128
                && r < 128
                && g < 128
                && b < 128
            {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    (min_x != u32::MAX).then_some((min_x, min_y, max_x, max_y))
}

fn ink_count(image: &SvgImage, x0: u32, y0: u32, x1: u32, y1: u32) -> usize {
    let mut count = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            if let Some([r, g, b, a]) = image.pixel(x, y)
                && a > 128
                && r < 128
                && g < 128
                && b < 128
            {
                count += 1;
            }
        }
    }
    count
}

#[test]
fn tspan_x_repositions_following_glyphs_absolutely() {
    let baseline = render(&text("A<tspan>B</tspan>"));
    let positioned = render(&text("A<tspan x='100'>B</tspan>"));
    let (base_min_x, _, base_max_x, _) = ink_bounds(&baseline).expect("baseline ink");
    let (min_x, _, max_x, _) = ink_bounds(&positioned).expect("positioned ink");
    assert_eq!(
        base_min_x, min_x,
        "the glyph before the tspan keeps its position"
    );
    assert!(
        base_max_x < 60,
        "without x the second glyph advances naturally (max {base_max_x})"
    );
    assert!(
        max_x > 95,
        "x='100' moves the tspan's first glyph to x=100 (max {max_x})"
    );
    let base_ink = ink_count(&baseline, 0, 0, 200, 80);
    let moved_ink = ink_count(&positioned, 0, 0, 200, 80);
    assert!(
        base_ink.abs_diff(moved_ink) <= 10,
        "the same glyphs are painted in both runs ({base_ink} vs {moved_ink})"
    );
}

#[test]
fn tspan_dx_accumulates_relative_to_the_cursor() {
    let baseline = render(&text("A<tspan>B</tspan>"));
    let shifted = render(&text("A<tspan dx='40'>B</tspan>"));
    let (base_min_x, _, base_max_x, _) = ink_bounds(&baseline).expect("baseline ink");
    let (min_x, _, max_x, _) = ink_bounds(&shifted).expect("shifted ink");
    assert_eq!(base_min_x, min_x, "dx does not move the preceding glyph");
    assert!(
        max_x >= base_max_x + 35,
        "dx='40' shifts the following glyph by 40 (was {base_max_x}, now {max_x})"
    );
}

#[test]
fn tspan_dy_moves_the_baseline_down() {
    let baseline = render(&text("A<tspan>B</tspan>"));
    let shifted = render(&text("A<tspan dy='20'>B</tspan>"));
    let (_, _, _, base_bottom) = ink_bounds(&baseline).expect("baseline ink");
    let (_, _, _, bottom) = ink_bounds(&shifted).expect("shifted ink");
    assert!(
        bottom >= base_bottom + 15,
        "dy='20' lowers the following glyph (was {base_bottom}, now {bottom})"
    );
}

#[test]
fn tspan_without_positioning_attributes_is_byte_identical() {
    let split = render(&text("Hi<tspan>there</tspan>!<tspan>!</tspan>"));
    let plain = render(&text("Hithere!!"));
    assert_eq!(
        split.data, plain.data,
        "plain <tspan> elements must not change the rendered bytes"
    );
}

#[test]
fn tspan_x_list_advances_one_position_per_glyph() {
    let image = render(&text("A<tspan x='100 140'>BC</tspan>"));
    assert!(
        ink_count(&image, 95, 0, 130, 80) > 0,
        "the first listed position places B at x=100"
    );
    assert!(
        ink_count(&image, 134, 0, 175, 80) > 0,
        "the second listed position places C at x=140"
    );
    assert_eq!(
        ink_count(&image, 128, 0, 134, 80),
        0,
        "the list resets each glyph instead of advancing naturally"
    );
}

#[test]
fn tspan_single_x_list_value_only_positions_the_first_glyph() {
    let image = render(&text("A<tspan x='100'>BC</tspan>"));
    let (min_x, _, max_x, _) = ink_bounds(&image).expect("ink");
    assert!(min_x <= 5, "the parent glyph stays at x=5");
    assert!(
        max_x > 115,
        "C advances naturally after B placed at x=100 (max {max_x})"
    );
    assert!(
        ink_count(&image, 95, 0, 125, 80) > 0,
        "B is painted at x=100"
    );
}
