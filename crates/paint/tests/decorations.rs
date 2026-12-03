//! Text decoration, list marker and `visibility` tests (WP-4.9, paint side).
//!
//! These tests run the real HTML → styles → layout → display list → raster
//! pipeline with the bundled deterministic fonts, so they also exercise the
//! interaction between the IFC (baselines, line boxes) and the painter.

use megi_css::Color;
use megi_layout::Rect;
use megi_paint::{
    DisplayItem, DisplayList, MarkerKind, Pixmap, build_display_list, rasterize_display_list,
};

fn render(source: &str, width: u32, height: u32) -> (Pixmap, DisplayList) {
    let measurer = megi_layout::FontTextMeasurer::bundled().expect("bundled fonts must load");
    render_with_measurer(source, width, height, &measurer)
}

fn render_with_measurer(
    source: &str,
    width: u32,
    height: u32,
    measurer: &dyn megi_layout::TextMeasurer,
) -> (Pixmap, DisplayList) {
    let document = megi_html::parse_document(source, false);
    let styles = megi_paint::resolve_embedded_styles(&document);
    let viewport = Rect::new(0.0, 0.0, width as f32, height as f32);
    let layout_root =
        megi_layout::layout_document_with_measurer(&document, &styles, viewport, measurer)
            .expect("layout must produce a root box");
    let display_list = build_display_list(&layout_root, viewport);
    let pixmap = rasterize_display_list(&display_list, width, height);
    (pixmap, display_list)
}

fn text_items(display_list: &DisplayList) -> Vec<(&str, Rect, f32)> {
    display_list
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Text {
                text,
                rect,
                baseline,
                ..
            } => Some((text.as_str(), *rect, *baseline)),
            _ => None,
        })
        .collect()
}

#[test]
fn test_text_decoration_lines_are_painted_at_expected_offsets() {
    let (pixmap, display_list) = render(
        "<!doctype html><html><body style=\"margin:0;color:#000;font-family:'DejaVu Sans';\
         font-size:32px\"><p style=\"margin:0;text-decoration:underline overline \
         line-through\">HH</p></body></html>",
        300,
        120,
    );

    let text = text_items(&display_list)
        .into_iter()
        .find(|(text, _, _)| *text == "HH")
        .expect("HH text run");
    let (_, text_rect, baseline) = text;

    let decorations: Vec<Rect> = display_list
        .iter()
        .filter_map(|item| match item {
            DisplayItem::TextDecoration { rect, .. } => Some(*rect),
            _ => None,
        })
        .collect();
    assert_eq!(decorations.len(), 3, "underline + overline + line-through");

    let underline = decorations
        .iter()
        .copied()
        .find(|rect| rect.y > text_rect.y + baseline)
        .expect("underline below the baseline");
    let overline = decorations
        .iter()
        .copied()
        .find(|rect| rect.y < text_rect.y + baseline - 32.0 * 0.6)
        .expect("overline above the glyph ink");
    let line_through = decorations
        .iter()
        .copied()
        .find(|rect| {
            rect.y > text_rect.y + baseline - 32.0 * 0.6 && rect.y < text_rect.y + baseline
        })
        .expect("line-through between overline and baseline");

    assert!(
        overline.y < line_through.y && line_through.y < underline.y,
        "decoration order: {overline:?} < {line_through:?} < {underline:?}"
    );
    for rect in [underline, overline, line_through] {
        assert!(
            (rect.width - text_rect.width).abs() < 0.01,
            "decoration must span the text box width"
        );
        assert!(rect.height >= 1.0, "decoration must be at least 1px");
    }

    // Overline and underline fall outside the cap-height ink of "HH", so any
    // non-white pixel there must come from the decoration line itself.
    for rect in [underline, overline] {
        let sample_x = (rect.x + rect.width / 2.0) as u32;
        let sample_y = (rect.y + rect.height / 2.0) as u32;
        assert_ne!(
            pixmap.pixel(sample_x, sample_y),
            Color::WHITE,
            "decoration line at {rect:?} must paint pixels"
        );
    }
}

#[test]
fn test_visibility_visible_child_of_hidden_parent_is_painted() {
    // #1715: visibility is inherited but overridable; a descendant that explicitly
    // sets `visible` must be painted even when an ancestor is `hidden`.
    let (_pixmap, display_list) = render(
        "<!doctype html><html><body style=\"margin:0;background:#ffffff\">\
         <div style=\"visibility:hidden;background-color:#ff0000\">\
         <p style=\"visibility:visible\">visible child</p></div></body></html>",
        300,
        120,
    );

    assert!(
        text_items(&display_list)
            .iter()
            .any(|(text, ..)| *text == "visible child"),
        "a visibility:visible descendant of a hidden box must be painted"
    );
}

#[test]
fn test_visibility_hidden_boxes_and_text_are_not_painted() {
    let (pixmap, display_list) = render(
        "<!doctype html><html><body style=\"margin:0;background:#ffffff\">\
         <div style=\"background-color:#ff0000;visibility:hidden\">\
         <p>hidden</p></div>\
         <p style=\"margin:0\">visible</p></body></html>",
        300,
        120,
    );

    assert!(
        !display_list.iter().any(|item| matches!(
            item,
            DisplayItem::SolidColor { color, .. }
                if *color == Color::new(255, 0, 0, 255)
        )),
        "visibility: hidden must suppress the background"
    );
    assert!(
        !text_items(&display_list)
            .iter()
            .any(|(text, ..)| *text == "hidden"),
        "visibility: hidden must suppress the text"
    );
    // The following visible paragraph still paints ink.
    assert!(
        pixmap.pixels.iter().any(|pixel| *pixel != Color::WHITE),
        "visible content must still paint"
    );
    let hidden_area = pixmap.pixel(10, 10);
    assert_eq!(hidden_area, Color::WHITE);
}

#[test]
fn test_disc_markers_are_painted_in_front_of_list_items() {
    let (pixmap, display_list) = render(
        "<!doctype html><html><body style=\"margin:0\">\
         <ul style=\"margin:0;padding-inline:40px\"><li>Item</li></ul>\
         </body></html>",
        300,
        120,
    );

    let markers: Vec<Rect> = display_list
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Marker { rect, kind, .. } if *kind == MarkerKind::Disc => Some(*rect),
            _ => None,
        })
        .collect();
    assert_eq!(markers.len(), 1, "one disc marker for the single item");
    let marker = markers[0];
    let item_text = text_items(&display_list)
        .into_iter()
        .find(|(text, ..)| text.contains("Item"))
        .expect("list item text");
    assert!(
        marker.x + marker.width <= item_text.1.x,
        "marker {:?} must sit left of the content at x={}",
        marker,
        item_text.1.x
    );
    let sample_x = (marker.x + marker.width / 2.0) as u32;
    let sample_y = (marker.y + marker.height / 2.0) as u32;
    assert_ne!(
        pixmap.pixel(sample_x, sample_y),
        Color::WHITE,
        "disc marker must paint pixels"
    );
}

#[test]
fn test_decimal_markers_are_numbered_from_one() {
    let (_pixmap, display_list) = render(
        "<!doctype html><html><body style=\"margin:0\">\
         <ol style=\"margin:0;padding-inline:40px\"><li>one</li><li>two</li></ol>\
         </body></html>",
        300,
        160,
    );

    let texts: Vec<String> = text_items(&display_list)
        .into_iter()
        .map(|(text, ..)| text.to_string())
        .collect();
    assert!(
        texts.iter().any(|text| text == "1."),
        "first decimal marker expected, got {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "2."),
        "second decimal marker expected, got {texts:?}"
    );
}

#[test]
fn test_list_style_none_paints_no_marker() {
    let (_pixmap, display_list) = render(
        "<!doctype html><html><body style=\"margin:0\">\
         <ul style=\"margin:0;padding-inline:40px;list-style-type:none\">\
         <li>Item</li></ul></body></html>",
        300,
        120,
    );
    assert!(
        !display_list
            .iter()
            .any(|item| matches!(item, DisplayItem::Marker { .. })),
        "list-style-type: none must not paint a marker"
    );
}

#[test]
fn text_decoration_thickness_uses_the_clamped_font_size() {
    // #1865: glyphs are rasterised at the clamped size (1024 px), so the decoration
    // thickness must use the same clamped font size instead of the raw 2000 px.
    let (_, list) = render(
        "<!doctype html><html><body style=\"margin:0;font-family:'DejaVu Sans';\
         font-size:2000px;text-decoration:underline\">HH</body></html>",
        200,
        120,
    );
    let thickness = list
        .iter()
        .find_map(|item| match item {
            DisplayItem::TextDecoration { rect, .. } => Some(rect.height),
            _ => None,
        })
        .expect("underline decoration");
    assert!(
        thickness <= 1024.0 / 14.0 + 0.01,
        "decoration must use clamped font size: {thickness}"
    );
}

fn decoration_rects(display_list: &DisplayList) -> Vec<Rect> {
    display_list
        .iter()
        .filter_map(|item| match item {
            DisplayItem::TextDecoration { rect, .. } => Some(*rect),
            _ => None,
        })
        .collect()
}

/// #2369: the three decoration lines must use the face tables of the font that
/// actually paints the run (CSS Text Decoration 3 §2.4-2.7) instead of `font-size`
/// heuristics. Bundled DejaVu Sans: `post.underlinePosition=-40`,
/// `post.underlineThickness=90`, `OS/2.yStrikeoutPosition=530`,
/// `yStrikeoutSize=102`, `hhea.ascender=1901`, em = 2048 units.
#[test]
fn text_decoration_lines_follow_the_face_tables() {
    const SIZE: f32 = 40.0;
    const UPEM: f32 = 2048.0;
    let (_, list) = render_with_measurer(
        "<!doctype html><html><body style=\"margin:0;font-family:'DejaVu Sans';font-size:40px\">\
         <p style=\"margin:0;padding-top:40px;text-decoration:underline overline \
         line-through\">HH</p></body></html>",
        400,
        200,
        &megi_layout::FontTextMeasurer::bundled().expect("bundled fonts must load"),
    );

    let (_, text_rect, fragment_baseline) = text_items(&list)
        .into_iter()
        .find(|(text, ..)| *text == "HH")
        .expect("HH text run");
    let baseline = text_rect.y + fragment_baseline;

    let decorations = decoration_rects(&list);
    assert_eq!(decorations.len(), 3, "underline + overline + line-through");
    let centre = |rect: &Rect| rect.y + rect.height / 2.0;
    let underline = decorations
        .iter()
        .copied()
        .find(|rect| centre(rect) > baseline)
        .expect("underline below the baseline");
    let overline = decorations
        .iter()
        .copied()
        .find(|rect| centre(rect) < baseline - SIZE * 0.6)
        .expect("overline above the glyph ink");
    let line_through = decorations
        .iter()
        .copied()
        .find(|rect| centre(rect) > baseline - SIZE * 0.6 && centre(rect) < baseline)
        .expect("line-through between overline and baseline");

    // post: centre = (position - thickness/2) / upem below the baseline.
    assert!(
        (centre(&underline) - (baseline + 85.0 / UPEM * SIZE)).abs() < 0.01,
        "underline centre {} expected {}",
        centre(&underline),
        baseline + 85.0 / UPEM * SIZE
    );
    assert!(
        (underline.height - 90.0 / UPEM * SIZE).abs() < 0.01,
        "underline thickness {}",
        underline.height
    );
    // OS/2 strikeout: centre = (position - size/2) / upem above the baseline.
    assert!(
        (centre(&line_through) - (baseline - 479.0 / UPEM * SIZE)).abs() < 0.01,
        "line-through centre {} expected {}",
        centre(&line_through),
        baseline - 479.0 / UPEM * SIZE
    );
    assert!(
        (line_through.height - 102.0 / UPEM * SIZE).abs() < 0.01,
        "line-through thickness {}",
        line_through.height
    );
    // Overline: ascender above the baseline, underline thickness reused.
    assert!(
        (centre(&overline) - (baseline - 1901.0 / UPEM * SIZE)).abs() < 0.01,
        "overline centre {} expected {}",
        centre(&overline),
        baseline - 1901.0 / UPEM * SIZE
    );
    assert!(
        (overline.height - 90.0 / UPEM * SIZE).abs() < 0.01,
        "overline thickness {}",
        overline.height
    );
}

/// #2369 fallback: a measurer without face tables (the deterministic
/// `DefaultTextMeasurer`) must keep the pre-existing em-derived geometry exactly.
#[test]
fn text_decoration_lines_fall_back_to_em_heuristics_without_face_tables() {
    const SIZE: f32 = 32.0;
    let (_, list) = render_with_measurer(
        "<!doctype html><html><body style=\"margin:0;font-family:'DejaVu Sans';font-size:32px\">\
         <p style=\"margin:0;padding-top:30px;text-decoration:underline overline \
         line-through\">HH</p></body></html>",
        400,
        200,
        &megi_layout::DefaultTextMeasurer,
    );

    let (_, text_rect, fragment_baseline) = text_items(&list)
        .into_iter()
        .find(|(text, ..)| *text == "HH")
        .expect("HH text run");
    let baseline = text_rect.y + fragment_baseline;
    let decorations = decoration_rects(&list);
    assert_eq!(decorations.len(), 3, "underline + overline + line-through");
    let centre = |rect: &Rect| rect.y + rect.height / 2.0;
    let thickness = SIZE / 14.0;

    let underline = decorations
        .iter()
        .copied()
        .find(|rect| centre(rect) > baseline)
        .expect("underline below the baseline");
    let overline = decorations
        .iter()
        .copied()
        .find(|rect| centre(rect) < baseline - SIZE * 0.6)
        .expect("overline above the glyph ink");
    let line_through = decorations
        .iter()
        .copied()
        .find(|rect| centre(rect) > baseline - SIZE * 0.6 && centre(rect) < baseline)
        .expect("line-through between overline and baseline");

    for (name, rect, expected_centre) in [
        ("underline", underline, baseline + SIZE * 0.12),
        ("line-through", line_through, baseline - SIZE * 0.3),
        ("overline", overline, baseline - SIZE * 0.8),
    ] {
        assert!(
            (centre(&rect) - expected_centre).abs() < 0.01,
            "{name} centre {} expected {expected_centre}",
            centre(&rect)
        );
        assert!(
            (rect.height - thickness).abs() < 0.01,
            "{name} thickness {} expected {thickness}",
            rect.height
        );
    }
}
