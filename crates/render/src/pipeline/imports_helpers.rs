//! Sheet parsing/caching and author-sheet insertion helpers for the
//! `@import` walk (split from `imports` for the per-file size cap).

pub(super) fn parse_cached_sheet(
    css_cache: Option<&crate::cache::SharedCssCache>,
    css_text: &str,
) -> megi_css::Stylesheet {
    match css_cache {
        Some(cache) => cache.parse_stylesheet(css_text),
        None => megi_css::parse_stylesheet(css_text),
    }
}

/// Adds an author sheet, scoping it to its shadow tree when it has one
/// (CSS Scoping Level 1 §3).
pub(super) fn add_author_stylesheet(
    collection: &mut megi_css::StyleCollection,
    sheet: &megi_css::Stylesheet,
    shadow: Option<megi_css::ShadowContext>,
) {
    match shadow {
        Some(shadow) => {
            collection.add_stylesheet_with_shadow(sheet, megi_css::Origin::Author, shadow)
        }
        None => collection.add_stylesheet(sheet, megi_css::Origin::Author),
    }
}
