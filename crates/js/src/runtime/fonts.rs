//! `document.fonts` — CSS Font Loading Module Level 3
//! (<https://drafts.csswg.org/css-font-loading/>).
//!
//! `Document includes FontFaceSource` (§4) exposes `document.fonts`, a `FontFaceSet` (§3)
//! whose entries are the document's CSS-connected `@font-face` faces plus the ones a script
//! adds through `add()`, and whose `load()`/`check()` arguments are CSS `font` values.
//! `FontFace` (§2) is the object a script constructs and can `load()`.
//!
//! ## Where the surface lives
//!
//! The IDL surface is JS (`fonts_api.js`, evaluated once by [`install_fonts`]) because a
//! `FontFaceSet` is Set-like, iterable and an `EventTarget`, and because
//! [`crate::host::Host`] deliberately stores no `JsObject`. Rust contributes only narrow
//! hooks and the font-pipeline data:
//!
//! - [`query`] parses the CSS `font` shorthand with the `megi_css` cascade parser.
//! - `install` registers `__megi_fonts_parse`, `__megi_fonts_available` and
//!   `__megi_fonts_declared`, which read the injected [`FontProvider`] (the DAG forbids
//!   `js` from importing `fonts`/`render`, so the trait lives on the consumer side).
//!
//! [`FontProvider`]: crate::providers::FontProvider
//!
//! ## Honest states
//!
//! Megi decodes web fonts in the render `webfonts` stage, which runs *after* the script
//! stage, so a script can never observe a pending font load: `status` is `"loaded"` from
//! construction and `ready` is already fulfilled (§3 "switch the FontFaceSet to loaded"
//! with an empty `[[LoadingFonts]]`). A face the engine cannot resolve is never reported
//! as loaded — `load()` rejects with `NetworkError` per §2.2 step 5.1 — and
//! `document.fonts.load()` resolves with the faces that actually loaded, an empty list
//! when none could (the task-level deviation from §3.2's reject-on-failure prose is
//! documented in `fonts_api.js`).

use super::*;

mod install;
mod query;

pub(crate) use install::install_fonts;
pub(crate) use query::parse_font_families;

#[cfg(test)]
mod font_request_tests {
    use super::*;

    #[test]
    fn parses_a_family_list_and_unquotes_it() {
        let families = parse_font_families("16px Inter, \"Helvetica Neue\", sans-serif")
            .expect("a valid font shorthand");
        assert_eq!(families, ["Inter", "Helvetica Neue", "sans-serif"]);
    }

    #[test]
    fn parses_the_style_and_weight_prefixes() {
        let families = parse_font_families("italic small-caps 700 16px/1.5 Menlo, monospace")
            .expect("a valid font shorthand");
        assert_eq!(families, ["Menlo", "monospace"]);
    }

    #[test]
    fn rejects_values_css_cannot_parse() {
        // §3 step 1: an invalid `font` value and a CSS-wide keyword are both syntax errors.
        for value in [
            "",
            "not a font",
            "inherit",
            "16px",
            "12px Inter; color: red",
        ] {
            assert!(
                parse_font_families(value).is_none(),
                "{value:?} must not parse as a font shorthand"
            );
        }
    }
}
