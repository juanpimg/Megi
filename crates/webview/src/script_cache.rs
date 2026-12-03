//! Cross-render normalized-script-source cache owned by one [`super::WebView`].
//!
//! Boa compiled scripts are realm-bound, so each render still parses its own AST.
//! Sharing the normalized source avoids repeating preprocess work on same-URL
//! re-renders (viewport → full page → scroll bands). A navigation clears it.

#[cfg(feature = "full")]
use std::sync::{Arc, Mutex, PoisonError};

use megi_render::RenderOptions;

#[cfg(feature = "full")]
#[derive(Default)]
pub(super) struct WebViewScriptCache {
    sources: Arc<megi_render::ScriptSourceCache>,
    url: Mutex<Option<String>>,
}

#[cfg(not(feature = "full"))]
#[derive(Default)]
pub(super) struct WebViewScriptCache;

#[cfg(feature = "full")]
impl WebViewScriptCache {
    pub(super) fn apply_to(&self, options: &mut RenderOptions, url: &str) {
        let mut cached_url = self.url.lock().unwrap_or_else(PoisonError::into_inner);
        if cached_url.as_deref() != Some(url) {
            self.sources.clear();
            *cached_url = Some(url.to_owned());
        }
        drop(cached_url);
        options.script_source_cache = Some(Arc::clone(&self.sources));
    }

    pub(super) fn clear_for_navigation(&self) {
        self.sources.clear();
        *self.url.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

#[cfg(not(feature = "full"))]
impl WebViewScriptCache {
    pub(super) fn apply_to(&self, _options: &mut RenderOptions, _url: &str) {}

    pub(super) fn clear_for_navigation(&self) {}
}
