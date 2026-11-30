use super::*;

#[test]
fn test_css_style_class_id_and_inline_cascade() {
    let image = render_at(
        &svg_doc(
            30.0,
            10.0,
            "<style>rect { fill: #ff0000 } .a { fill: #00ff00 } #b { fill: #0000ff }</style>\
             <rect x='0' width='10' height='10' class='a'/>\
             <rect x='10' width='10' height='10' id='b'/>\
             <rect x='20' width='10' height='10' class='a' style='fill:#ffff00'/>",
        ),
        30,
        10,
    );
    assert_eq!(pixel(&image, 5, 5), [0, 255, 0, 255]);
    assert_eq!(pixel(&image, 15, 5), [0, 0, 255, 255]);
    assert_eq!(pixel(&image, 25, 5), [255, 255, 0, 255]);
}

#[test]
fn test_selector_list_uses_matching_selector_specificity() {
    // Selectors L4 §4.1 / CSS Cascading 4 §6.4: a `rect` without the `#hero`
    // id must get the specificity of the selector that actually matched it,
    // so the later `rect` rule wins (#2362).
    let image = render_at(
        &svg_doc(
            10.0,
            10.0,
            "<style>#hero, rect { fill: #ff0000 } rect { fill: #0000ff }</style>\
             <rect width='10' height='10'/>",
        ),
        10,
        10,
    );
    assert_eq!(pixel(&image, 5, 5), [0, 0, 255, 255]);
}

#[test]
fn test_css_descendant_selector_overrides_presentation_attribute() {
    let image = render_at(
        &svg_doc(
            10.0,
            10.0,
            "<style>g rect { fill: #00ff00 }</style>\
             <g><rect width='10' height='10' fill='#ff0000'/></g>",
        ),
        10,
        10,
    );
    assert_eq!(pixel(&image, 5, 5), [0, 255, 0, 255]);
}

#[test]
fn test_child_combinator_does_not_match_grandchildren() {
    // Selectors L4 §4.2: `>` selects only immediate children, unlike the space.
    let image = render_at(
        &svg_doc(
            10.0,
            10.0,
            "<style>svg > g > rect { fill: #ff0000 }</style>\
             <g><g><rect width='10' height='10' fill='#00ff00'/></g></g>",
        ),
        10,
        10,
    );
    assert_eq!(
        pixel(&image, 5, 5),
        [0, 255, 0, 255],
        "grandchild must keep its presentation fill"
    );
    let direct = render_at(
        &svg_doc(
            10.0,
            10.0,
            "<style>svg > g > rect { fill: #ff0000 }</style>\
             <g><rect width='10' height='10' fill='#00ff00'/></g>",
        ),
        10,
        10,
    );
    assert_eq!(
        pixel(&direct, 5, 5),
        [255, 0, 0, 255],
        "direct child matches"
    );
}

#[test]
fn test_css_inside_cdata_and_inherited_by_group() {
    let image = render_at(
        &svg_doc(
            10.0,
            10.0,
            "<style><![CDATA[.card { fill: #3366cc }]]></style>\
             <g class='card'><rect width='10' height='10'/></g>",
        ),
        10,
        10,
    );
    assert_eq!(pixel(&image, 5, 5), [0x33, 0x66, 0xcc, 255]);
}
