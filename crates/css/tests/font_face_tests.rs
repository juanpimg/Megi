//! `@font-face` parsing tests (CSS Fonts 4 §4.1): descriptors, src lists, malformed rules.

use megi_css::parse_stylesheet;

#[test]
fn parses_woff2_and_ttf_sources_with_formats() {
    let sheet = parse_stylesheet(
        r#"
        @font-face {
            font-family: "Open Sans";
            src: url("fonts/OpenSans.woff2") format("woff2"),
                 url(https://example.com/OpenSans.ttf) format("truetype");
            font-weight: 400;
            font-style: normal;
            font-display: swap;
            unicode-range: U+0000-00FF;
        }
        body { color: red; }
        "#,
    );
    assert_eq!(sheet.font_faces.len(), 1);
    let face = &sheet.font_faces[0];
    assert_eq!(face.family, "Open Sans");
    assert_eq!(face.weight, "400");
    assert_eq!(face.style, "normal");
    assert_eq!(face.sources.len(), 2);
    assert_eq!(face.sources[0].0, "fonts/OpenSans.woff2");
    assert_eq!(face.sources[0].1, "woff2");
    assert_eq!(face.sources[1].0, "https://example.com/OpenSans.ttf");
    assert_eq!(face.sources[1].1, "truetype");
    assert_eq!(face.woff2_source(), Some("fonts/OpenSans.woff2"));
    // The font-face does not leak into the cascade as a style rule.
    assert_eq!(sheet.rules.len(), 1);
}

#[test]
fn unquoted_format_keyword_is_recorded_verbatim() {
    // CSS Fonts 4 §4.3.1: <font-format> = [ <string> | collection | ... | woff2 ], so the
    // bare-keyword spelling carries the same information as the quoted one.
    let sheet = parse_stylesheet("@font-face { font-family: F; src: url(f.woff2) format(woff2); }");
    assert_eq!(
        sheet.font_faces[0].sources,
        vec![(String::from("f.woff2"), String::from("woff2"))]
    );
}

#[test]
fn format_is_optional_and_unquoted_url_is_accepted() {
    let sheet =
        parse_stylesheet("@font-face { font-family: Unquoted Family; src: url(font.woff2); }");
    assert_eq!(sheet.font_faces.len(), 1);
    assert_eq!(sheet.font_faces[0].family, "Unquoted Family");
    assert_eq!(
        sheet.font_faces[0].sources,
        vec![("font.woff2".to_string(), String::new())]
    );
    assert_eq!(sheet.font_faces[0].weight, "400");
    assert_eq!(sheet.font_faces[0].style, "normal");
}

#[test]
fn normalizes_bold_and_italic_descriptors() {
    let sheet = parse_stylesheet(
        "@font-face { font-family: F; font-weight: bold; font-style: italic; src: url(f.woff2); }",
    );
    assert_eq!(sheet.font_faces[0].weight, "700");
    assert_eq!(sheet.font_faces[0].style, "italic");
}

#[test]
fn malformed_font_face_rules_are_ignored() {
    // Missing family.
    assert!(
        parse_stylesheet("@font-face { src: url(f.woff2); }")
            .font_faces
            .is_empty()
    );
    // Missing src.
    assert!(
        parse_stylesheet("@font-face { font-family: F; }")
            .font_faces
            .is_empty()
    );
    // Unknown descriptors only.
    assert!(
        parse_stylesheet("@font-face { font-display: swap; unicode-range: U+0000; }")
            .font_faces
            .is_empty()
    );
    // A bad rule does not discard the rest of the stylesheet.
    let sheet = parse_stylesheet(
        "@font-face { } @font-face { font-family: Good; src: url(g.woff2) } body { margin: 0 }",
    );
    assert_eq!(sheet.font_faces.len(), 1);
    assert_eq!(sheet.font_faces[0].family, "Good");
    assert_eq!(sheet.rules.len(), 1);
}

#[test]
fn missing_unicode_range_descriptor_covers_all_codepoints() {
    let sheet = parse_stylesheet("@font-face { font-family: F; src: url(f.woff2); }");
    assert_eq!(sheet.font_faces.len(), 1);
    assert!(sheet.font_faces[0].unicode_ranges.is_empty());
}

#[test]
fn parses_unicode_range_descriptor_forms() {
    // CSS Fonts 4 §4.5: `unicode-range` accepts single codepoints, `U+XXXX-YYYY`
    // intervals and `?` wildcards, in a case-insensitive comma-separated list.
    let sheet = parse_stylesheet(
        r#"
        @font-face {
            font-family: "Open Sans";
            src: url(f.woff2) format("woff2");
            unicode-range: U+0000-00FF, U+4??, U+26, u+10FFFF;
        }
        "#,
    );
    assert_eq!(sheet.font_faces.len(), 1);
    assert_eq!(
        sheet.font_faces[0].unicode_ranges,
        vec![
            (0x0000, 0x00FF),
            (0x0400, 0x04FF),
            (0x0026, 0x0026),
            (0x10FFFF, 0x10FFFF),
        ]
    );
}

#[test]
fn invalid_unicode_range_descriptor_is_ignored_entirely() {
    // CSS Fonts 4 §4.5: values outside 0..=10FFFF, inverted intervals and
    // wildcards wider than the Unicode space invalidate the descriptor; the
    // face then falls back to the initial `U+0-10FFFF` (every codepoint).
    for bad in ["U+110000", "U+0-7F, U+110000", "U+10-0", "U+??????"] {
        let css =
            format!("@font-face {{ font-family: F; src: url(f.woff2); unicode-range: {bad}; }}");
        let sheet = parse_stylesheet(&css);
        assert_eq!(sheet.font_faces.len(), 1, "{bad}");
        assert!(
            sheet.font_faces[0].unicode_ranges.is_empty(),
            "invalid descriptor `{bad}` must be ignored"
        );
    }
}

#[test]
fn tokenizes_unicode_range_tokens() {
    use megi_css::token::CssToken;
    use megi_css::tokenizer::tokenize;

    assert_eq!(
        tokenize("U+4??"),
        vec![
            CssToken::UnicodeRange {
                start: 0x400,
                end: 0x4FF
            },
            CssToken::Eof,
        ]
    );
    assert_eq!(
        tokenize("U+0000-00FF"),
        vec![
            CssToken::UnicodeRange {
                start: 0,
                end: 0xFF
            },
            CssToken::Eof,
        ]
    );
    assert_eq!(
        tokenize("u+26"),
        vec![
            CssToken::UnicodeRange {
                start: 0x26,
                end: 0x26
            },
            CssToken::Eof,
        ]
    );
    // The token serializer round-trips the canonical form so a re-tokenization
    // of an already parsed declaration keeps the same interval.
    assert_eq!(
        tokenize("U+0-7F"),
        vec![
            CssToken::UnicodeRange {
                start: 0,
                end: 0x7F
            },
            CssToken::Eof,
        ]
    );
}
