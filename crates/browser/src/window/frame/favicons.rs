//! Window-side favicon cache wiring (#2384).
//!
//! `favicon::for_page` decodes `<link rel=icon>` / `favicon.ico`, but the window
//! path used to draw only `Favicon::fallback(title)`. Frames populate this cache;
//! `present` reads it in visible-tab order so the strip, rail and sidebar show
//! the real icon. Headless paths call `for_page` directly and are unchanged.

use super::super::*;
use crate::favicon::{self, Favicon, FaviconCache};

/// Caches the favicon of an applied frame under its origin key (#2384).
///
/// Patched-DOM renders carry a `data:` document URL; callers pass the real page
/// URL so relative icon links and the fetch scheme check use the actual site.
pub(in crate::window) fn cache_frame_favicon(
    cache: &mut FaviconCache,
    document: &megi_webview::core::Document,
    document_url: &str,
    options: &megi_webview::render::RenderOptions,
) {
    let Ok(url) = megi_webview::net::Url::parse(document_url) else {
        return;
    };
    let key = favicon::origin_key(&url);
    cache.get_or_insert_with(&key, || favicon::for_page(document, &url, options));
}

/// Favicons for the visible tabs, in the same order as `workspace_chrome_titles`.
/// Unknown origins still get the deterministic fallback dot.
pub(in crate::window) fn tab_favicons(
    cache: &FaviconCache,
    tabs: &TabsState,
) -> Vec<Option<Favicon>> {
    tabs.visible_tabs()
        .map(|tab| {
            megi_webview::net::Url::parse(&tab.url)
                .ok()
                .and_then(|url| cache.get(&favicon::origin_key(&url)))
                .or_else(|| Some(Favicon::fallback(&tab.display_title())))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabs::TabsState;

    #[test]
    fn window_uses_real_favicon_from_cache_for_visible_tab() {
        // #2384: an actual decoded icon must reach the visible-tab list; before
        // the wiring the window always produced `Favicon::fallback(title)`.
        let dir = std::env::temp_dir().join(format!("megi-favicon-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let icon = dir.join("icon.png");
        std::fs::write(&icon, megi_webview::paint::Pixmap::new(16, 16).to_png()).expect("icon");
        let url = format!("file://{}/index.html", dir.display());
        let document = megi_webview::html::parse_document(
            "<html><head><link rel=icon href=icon.png></head><body></body></html>",
            false,
        );

        let mut cache = FaviconCache::new();
        cache_frame_favicon(&mut cache, &document, &url, &Default::default());
        let tabs = TabsState::new(&url);
        let icons = tab_favicons(&cache, &tabs);

        assert_eq!(icons.len(), 1);
        assert!(
            icons[0].expect("favicon").pixels.is_some(),
            "window must use the decoded icon, not the fallback dot"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
