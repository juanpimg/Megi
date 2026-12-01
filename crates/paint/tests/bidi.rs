//! HTML §3.2.6.5 directionality: `dir=auto` and `<bdi>` (#2370).

use megi_layout::Rect;
use megi_paint::{build_display_list, resolve_embedded_styles};

/// Returns `(x, text)` for every painted text item, left to right in list order.
fn painted(body: &str) -> Vec<(f32, String)> {
    let source = format!("<!doctype html><html><body style=\"margin:0\">{body}</body></html>");
    let doc = megi_html::parse_document(&source, false);
    let styles = resolve_embedded_styles(&doc);
    let viewport = Rect::new(0.0, 0.0, 400.0, 200.0);
    let measurer = megi_layout::FontTextMeasurer::bundled().expect("bundled fonts");
    let layout = megi_layout::layout_document_with_measurer(&doc, &styles, viewport, &measurer)
        .expect("layout");
    let display_list = build_display_list(&layout, viewport);
    display_list
        .iter()
        .filter_map(|item| match item {
            megi_paint::DisplayItem::Text { text, rect, .. } => Some((rect.x, text.clone())),
            _ => None,
        })
        .collect()
}

fn joined(runs: &[(f32, String)]) -> String {
    runs.iter()
        .map(|(_, text)| text.as_str())
        .collect::<Vec<_>>()
        .join("")
}

#[test]
fn dir_auto_resolves_rtl_from_the_first_strong_character() {
    // HTML §3.2.6.5: `dir=auto` takes the direction of the first strong character,
    // so an Arabic paragraph is laid out exactly like `dir=rtl`.
    let explicit = painted("<p dir=\"rtl\">שלום עולם</p>");
    let automatic = painted("<p dir=\"auto\">שלום עולם</p>");
    assert!(
        !explicit.is_empty() && !automatic.is_empty(),
        "no text painted"
    );
    assert_eq!(joined(&automatic), joined(&explicit));
    assert!(
        automatic.iter().all(|(x, _)| *x > 100.0),
        "an auto-RTL paragraph starts at the right edge (got {automatic:?})"
    );
}

#[test]
fn dir_auto_keeps_latin_left_to_right() {
    let runs = painted("<p dir=\"auto\">Hello world</p>");
    let text = joined(&runs);
    assert_eq!(text, "Hello world", "automatic LTR text keeps its order");
    assert!(
        runs.iter().all(|(x, _)| *x < 100.0),
        "auto-LTR text starts at the left edge (got {runs:?})"
    );
}

#[test]
fn bdi_defaults_to_first_strong_character() {
    // HTML §3.2.6.5: `<bdi>` behaves as `dir=auto` when it has no `dir` attribute.
    let runs = painted("<bdi style=\"display:block\">שלום עולם</bdi>");
    assert!(!runs.is_empty(), "no text painted");
    assert_eq!(joined(&runs), "םלוע םולש");
    assert!(
        runs.iter().all(|(x, _)| *x > 100.0),
        "an auto-RTL bdi block starts at the right edge (got {runs:?})"
    );
}
