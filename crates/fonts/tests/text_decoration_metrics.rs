//! Text-decoration line geometry extracted from the face tables (#2369).
//!
//! CSS Text Decoration 3 §2.4–2.7: the UA should take the underline position and
//! thickness from the font wherever the format provides them. These tests pin the
//! extraction from the bundled DejaVu faces (`post`, `OS/2` and `hhea`) so the
//! painter does not have to fall back to `font-size` heuristics.

use megi_fonts::{FontDatabase, FontStyle};

/// Bundled DejaVu faces use a 2048-unit em.
const BUNDLED_UPEM: f32 = 2048.0;

#[test]
fn bundled_dejavu_exposes_post_and_os2_decoration_metrics() {
    let db = FontDatabase::load_bundled().expect("bundled fonts must load");
    let metrics = db
        .text_decoration_metrics(&["DejaVu Sans"], 400, FontStyle::Normal)
        .expect("face resolution must succeed")
        .expect("DejaVu Sans ships post and OS/2 tables");

    // `post.underlinePosition = -40` is the distance to the *top* edge of the bar;
    // convert it to the centre like FreeType/Skia do: `position - thickness / 2`.
    assert!(
        (metrics.underline_position - (-85.0 / BUNDLED_UPEM)).abs() < 1e-5,
        "underline_position = {}",
        metrics.underline_position
    );
    assert!(
        (metrics.underline_thickness - (90.0 / BUNDLED_UPEM)).abs() < 1e-5,
        "underline_thickness = {}",
        metrics.underline_thickness
    );

    // `OS/2.yStrikeoutPosition = 530` (top edge, positive up) and `yStrikeoutSize = 102`.
    assert!(
        (metrics.line_through_position - (479.0 / BUNDLED_UPEM)).abs() < 1e-5,
        "line_through_position = {}",
        metrics.line_through_position
    );
    assert!(
        (metrics.line_through_thickness - (102.0 / BUNDLED_UPEM)).abs() < 1e-5,
        "line_through_thickness = {}",
        metrics.line_through_thickness
    );

    // OpenType has no overline metric: use the ascender (`hhea.ascender = 1901`),
    // the same convention Blink uses for its `text-top` overline.
    assert!(
        (metrics.overline_position - (1901.0 / BUNDLED_UPEM)).abs() < 1e-5,
        "overline_position = {}",
        metrics.overline_position
    );
}

#[test]
fn bold_face_reports_the_same_decoration_geometry_as_regular() {
    // Bold DejaVu carries the same `post`/`OS/2` values, which makes weight changes
    // invisible to decoration placement (like in browsers).
    let db = FontDatabase::load_bundled().expect("bundled fonts must load");
    let regular = db
        .text_decoration_metrics(&["DejaVu Sans"], 400, FontStyle::Normal)
        .expect("face resolution")
        .expect("regular metrics");
    let bold = db
        .text_decoration_metrics(&["DejaVu Sans"], 700, FontStyle::Normal)
        .expect("face resolution")
        .expect("bold metrics");
    assert_eq!(regular, bold);
}
