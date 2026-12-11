//! Dynamic CSS pseudo-class state in the render pipeline (R112).
//!
//! Render resolves styles with an empty `megi_css::StateContext` (no pointer/focus ownership) but
//! `megi_css::state` derives `:checked`/`:disabled`/`:placeholder-shown`/... from the DOM and
//! honours the documented `data-megi-*` attributes, so static documents can model host state
//! (the shell injects `data-megi-focused` after interactions).
//!
//! Form controls (`<input>`) are painted as replaced boxes whose gray placeholder covers the
//! content background; the fixture therefore proves `:checked`/`:disabled`/`:focus` on them
//! through their **CSS border colour** and through the returned computed styles, and uses
//! non-replaced elements (`div`/`button`) for full-background pixel checks.

use std::path::Path;

use megi_render::{RenderOptions, Viewport, render_url};

fn fixture_path(name: &str) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/render");
    format!("file://{}", dir.join(name).display())
}

fn options() -> RenderOptions {
    RenderOptions {
        viewport: Viewport::new(400, 400).expect("viewport"),
        ..RenderOptions::default()
    }
}

fn render_fixture(name: &str) -> megi_render::RenderOutput {
    render_url(&fixture_path(name), &options())
        .unwrap_or_else(|error| panic!("render {name}: {error}"))
}

fn count_color(pixmap: &megi_paint::Pixmap, color: megi_css::Color) -> usize {
    pixmap
        .pixels
        .iter()
        .filter(|pixel| **pixel == color)
        .count()
}

/// Counts pixels whose RGB channels are within `tolerance` of `color`.
///
/// Text antialiasing (and the generic-family metrics) leaves few fully covered pixels
/// on thin serif strokes; requiring an exact match made this paint assertion depend on
/// the platform font rather than on the visited-link colour.
fn count_near_color(pixmap: &megi_paint::Pixmap, color: megi_css::Color, tolerance: u8) -> usize {
    pixmap
        .pixels
        .iter()
        .filter(|pixel| {
            pixel.a == color.a
                && pixel.r.abs_diff(color.r) <= tolerance
                && pixel.g.abs_diff(color.g) <= tolerance
                && pixel.b.abs_diff(color.b) <= tolerance
        })
        .count()
}

const GREEN_BORDER: megi_css::Color = megi_css::Color::new(0x00, 0xFF, 0x00, 0xFF);
const DARK_GREEN: megi_css::Color = megi_css::Color::new(0x00, 0x66, 0x00, 0xFF);
const RED: megi_css::Color = megi_css::Color::new(0xFF, 0x00, 0x00, 0xFF);
const BLUE: megi_css::Color = megi_css::Color::new(0x00, 0x00, 0xFF, 0xFF);
const YELLOW: megi_css::Color = megi_css::Color::new(0xFF, 0xFF, 0x00, 0xFF);
const MAGENTA: megi_css::Color = megi_css::Color::new(0xFF, 0x00, 0xFF, 0xFF);
const BLACK: megi_css::Color = megi_css::Color::new(0x00, 0x00, 0x00, 0xFF);

#[test]
fn input_checked_border_paints_in_the_png() {
    let output = render_fixture("css_state.html");
    let green = count_color(&output.pixmap, GREEN_BORDER);
    assert!(
        green > 400,
        "checked <input> must paint its green border, got {green} px"
    );
    assert!(green < 1_000, "only one input is checked, got {green} px");
}

#[test]
fn input_disabled_and_focus_borders_paint_in_the_png() {
    let output = render_fixture("css_state.html");
    let red = count_color(&output.pixmap, RED);
    assert!(
        red > 1_000,
        "disabled button background + disabled input border must paint red, got {red} px"
    );
    let yellow = count_color(&output.pixmap, YELLOW);
    assert!(
        yellow > 1_000,
        "focused div background + data-megi-focused input border must paint, got {yellow} px"
    );
}

#[test]
fn placeholder_shown_border_requires_an_empty_value() {
    let output = render_fixture("css_state.html");
    let magenta = count_color(&output.pixmap, MAGENTA);
    assert!(
        magenta > 1_000,
        "placeholder-shown div + empty placeholder input border must paint magenta, got {magenta} px"
    );
    assert!(
        count_color(&output.pixmap, BLACK) > 800,
        "filled text input and the plain div keep black paint"
    );
}

#[test]
fn not_composites_paint_for_unchecked_enabled_controls() {
    let output = render_fixture("css_state.html");
    // `button:not(:disabled):not(:checked)` paints exactly the enabled button blue.
    let blue = count_color(&output.pixmap, BLUE);
    assert!(
        blue > 700,
        "compound :not() selector must paint the enabled button, got {blue} px"
    );
    assert!(blue < 1_600, "compound :not() must not leak, got {blue} px");
    // `div:checked` paints the data-megi-checked div dark green.
    assert!(
        count_color(&output.pixmap, DARK_GREEN) > 700,
        "data-megi-checked div must match :checked and paint"
    );
}

#[test]
fn computed_styles_reflect_the_dynamic_states() {
    let output = render_fixture("css_state.html");
    let mut input_backgrounds = Vec::new();
    for (node_id, style) in &output.styles {
        if let Some(element) = output.document.node(*node_id).as_element()
            && element.local_name.eq_ignore_ascii_case("input")
        {
            input_backgrounds.push(style.background_color);
        }
    }
    assert_eq!(input_backgrounds.len(), 5, "fixture has five inputs");
    assert!(input_backgrounds.contains(&GREEN_BORDER), "input:checked");
    assert!(input_backgrounds.contains(&RED), "input:disabled");
    assert!(
        input_backgrounds.contains(&YELLOW),
        "input:focus (data-megi-focused)"
    );
    assert!(
        input_backgrounds.contains(&MAGENTA),
        "input:placeholder-shown (empty value)"
    );
    assert!(
        input_backgrounds.contains(&BLACK),
        "filled text input keeps black"
    );
}

const VISITED_GREY: megi_css::Color = megi_css::Color::new(0x82, 0x82, 0x82, 0xFF);

fn id_color(output: &megi_render::RenderOutput, wanted: &str) -> megi_css::Color {
    let body = output.document.body().expect("body");
    let node = output
        .document
        .descendants(body)
        .find(|id| {
            output
                .document
                .node(*id)
                .as_element()
                .and_then(|element| element.get_attribute("id"))
                .as_deref()
                == Some(wanted)
        })
        .unwrap_or_else(|| panic!("missing #{wanted}"));
    output.styles[&node].color
}

/// Selectors 4 §3.6.2 / WHATWG HTML §15.3.2: the author's `a:visited` rule must win for links
/// the host marked as visited, while unvisited links keep `a:link`. Headless renders model
/// history with `data-megi-visited`, like the other dynamic states in this file.
#[test]
fn visited_links_use_the_author_visited_colour() {
    let output = render_fixture("visited_links.html");
    assert_eq!(id_color(&output, "seen"), VISITED_GREY, "a:visited");
    assert_eq!(id_color(&output, "fresh"), BLACK, "a:link");
    let seen_run = output
        .display_list
        .items
        .iter()
        .find_map(|item| match item {
            megi_display::DisplayItem::Text {
                text, rect, color, ..
            } if text == "visited" => Some((*rect, *color)),
            _ => None,
        })
        .expect("the visited link must paint a text run");
    assert_eq!(seen_run.1, VISITED_GREY, "a:visited text run colour");
    let ink = count_near_color(&output.pixmap, VISITED_GREY, 8);
    assert!(
        ink > 10,
        "visited link text must paint grey in the PNG, got {ink} px"
    );
}
