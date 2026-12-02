//! `FontRefInfo` round-trip across `@font-face` subsets that share a PostScript name.
//!
//! Fixtures: two subsets of DejaVu Sans (Bitstream Vera license, see
//! `fixtures/DejaVu-LICENSE.txt`) built from the same face. Splitting one web font
//! into ranges is what Google Fonts ships, and every subset keeps the PostScript
//! name of the original, so a consumer that resolves a shaped face by name alone
//! gets a sibling subset and rasterizes its glyph ids in the wrong face
//! (CSS Fonts 4 §4.5).

use megi_fonts::{FontDatabase, FontStyle, decode_web_font};

const LATIN: &[u8] = include_bytes!("fixtures/DejaVu-latin-subset.woff2");
const GREEK_LATIN: &[u8] = include_bytes!("fixtures/DejaVu-greek-latin-subset.woff2");

fn database() -> FontDatabase {
    let mut database = FontDatabase::new_with_bundled_fonts();
    // Registration order matters: the wider subset goes first, so a name-only
    // lookup always finds it before the face the run was shaped with.
    database
        .load_font_data_family(
            "Split Broad",
            decode_web_font(GREEK_LATIN).expect("decoded broad subset"),
        )
        .expect("broad alias registered");
    database
        .load_font_data_family(
            "Split Narrow",
            decode_web_font(LATIN).expect("decoded narrow subset"),
        )
        .expect("narrow alias registered");
    database
}

#[test]
fn subsets_sharing_a_post_script_name_resolve_to_their_own_face() {
    let database = database();
    let broad = database
        .font(
            &["Split Broad"],
            400,
            FontStyle::Normal,
            fontdb::Stretch::Normal,
        )
        .expect("broad face");
    let narrow = database
        .font(
            &["Split Narrow"],
            400,
            FontStyle::Normal,
            fontdb::Stretch::Normal,
        )
        .expect("narrow face");

    assert_eq!(
        broad.info().post_script_name,
        narrow.info().post_script_name,
        "the two subsets must collide on the PostScript name"
    );
    assert_ne!(
        broad.num_glyphs(),
        narrow.num_glyphs(),
        "the subsets must carry different glyph counts to expose the mix-up"
    );

    let re_resolved = database
        .font_by_ref(narrow.info())
        .expect("narrow face re-resolved");
    assert_eq!(
        re_resolved.num_glyphs(),
        narrow.num_glyphs(),
        "font_by_ref must return the face that produced the reference, not its sibling"
    );
    assert!(
        narrow.has_glyph('A') && re_resolved.has_glyph('A'),
        "the subset covers basic Latin"
    );
}
