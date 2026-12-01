//! `<text>` metrics and glyphs follow the caller-provided font database.
//!
//! SVG 1.1 §10.9 resolves `font-family` against the fonts available to the
//! document. `render_svg_with_limits_and_fonts` is the additive entry point a
//! browser uses to pass the page database (`@font-face` webfonts plus
//! `--system-fonts`), while the older entry points keep the bundled
//! deterministic DejaVu Sans set (#2314, #1665).

use std::path::PathBuf;

use megi_fonts::FontDatabase;
use megi_svg::{Limits, SvgImage, SvgOptions, render_svg_with_limits_and_fonts};

/// Alias the test fonts are registered under, standing in for an `@font-face`
/// `font-family` name.
const ALIAS: &str = "Test Sans";

fn fonts_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fonts")
}

fn font_bytes(relative: &str) -> Vec<u8> {
    std::fs::read(fonts_dir().join(relative))
        .unwrap_or_else(|error| panic!("read font fixture {relative}: {error}"))
}

/// Bundled database plus one face registered under [`ALIAS`], mirroring what the
/// page webfont loader does for `@font-face`.
fn database_with_alias(ttf: Vec<u8>) -> FontDatabase {
    let mut database = FontDatabase::new_with_bundled_fonts();
    database
        .load_font_data_family(ALIAS, ttf)
        .expect("register test font under the alias");
    database
}

/// Open Sans Regular latin subset (SIL OFL 1.1, see
/// `tests/fixtures/render/OFL-OpenSans.txt`), decoded from WOFF2.
fn open_sans_database() -> FontDatabase {
    let woff2 = font_bytes("tests/fixtures/OpenSans-Regular-latin.woff2");
    database_with_alias(megi_fonts::decode_web_font(&woff2).expect("decode WOFF2 fixture"))
}

/// The bundled DejaVu Sans face, registered under a second alias so the same
/// `font-family` resolves to a face with different advances.
fn dejavu_alias_database() -> FontDatabase {
    database_with_alias(font_bytes("assets/DejaVuSans.ttf"))
}

fn render(database: Option<&FontDatabase>, body: &str) -> SvgImage {
    let source =
        format!("<svg xmlns='http://www.w3.org/2000/svg' width='400' height='80'>{body}</svg>");
    render_svg_with_limits_and_fonts(
        source.as_bytes(),
        &SvgOptions::default(),
        &Limits::default(),
        database,
    )
    .expect("valid SVG")
}

/// Opaque bounding box `(min_x, min_y, max_x, max_y)` of the painted ink.
fn ink_bbox(image: &SvgImage) -> Option<(u32, u32, u32, u32)> {
    let mut bbox: Option<(u32, u32, u32, u32)> = None;
    for y in 0..image.height {
        for x in 0..image.width {
            if image.pixel(x, y).is_some_and(|pixel| pixel[3] > 0) {
                bbox = Some(match bbox {
                    None => (x, y, x, y),
                    Some((min_x, min_y, max_x, max_y)) => {
                        (min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y))
                    }
                });
            }
        }
    }
    bbox
}

const TEXT: &str =
    "<text x='4' y='56' font-size='40' font-family='Test Sans' fill='#000000'>MMMMMMMM</text>";

#[test]
fn caller_database_controls_text_advance() {
    let open_sans = open_sans_database();
    let dejavu = dejavu_alias_database();

    let open_sans_image = render(Some(&open_sans), TEXT);
    let dejavu_image = render(Some(&dejavu), TEXT);
    let open_sans_bbox = ink_bbox(&open_sans_image).expect("Open Sans ink");
    let dejavu_bbox = ink_bbox(&dejavu_image).expect("DejaVu ink");

    assert_ne!(
        open_sans_bbox.2, dejavu_bbox.2,
        "the raster must follow the passed face's advances: {open_sans_bbox:?} vs {dejavu_bbox:?}"
    );
    assert_ne!(
        open_sans_image.data, dejavu_image.data,
        "different faces must paint different glyph outlines"
    );
}

#[test]
fn caller_database_is_used_for_glyph_rasterization() {
    let database = open_sans_database();
    let body = "<text x='4' y='56' font-size='40' font-family='Test Sans' fill='#000000'>M</text>";

    let with_page_fonts = render(Some(&database), body);
    let with_bundled_only = render(None, body);

    assert!(
        ink_bbox(&with_page_fonts).is_some(),
        "the page database paints the aliased family"
    );
    assert_eq!(
        ink_bbox(&with_bundled_only),
        None,
        "the bundled set has no face for the alias, so the old path cannot paint it"
    );
    assert_ne!(with_page_fonts.data, with_bundled_only.data);
}

#[test]
fn bundled_families_are_unchanged_with_a_page_database() {
    let database = open_sans_database();
    let body =
        "<text x='4' y='56' font-size='40' font-family='DejaVu Sans' fill='#000000'>MM</text>";

    let default = render(None, body);
    let with_page_fonts = render(Some(&database), body);

    assert!(
        ink_bbox(&default).is_some(),
        "the bundled DejaVu face must still paint"
    );
    assert_eq!(
        default.data, with_page_fonts.data,
        "adding page fonts must not change text that already resolved in the bundled set"
    );
}
