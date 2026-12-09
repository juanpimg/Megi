//! Public observability and sharing hooks for the script caches.

use std::sync::Arc;

use super::*;

impl JsRuntime {
    /// Creates a runtime that shares `source_cache` with other realms of one WebView.
    pub fn with_script_source_cache(source_cache: Arc<ScriptSourceCache>) -> Result<Self, JsError> {
        let mut runtime = Self::new()?;
        runtime.source_cache = source_cache;
        Ok(runtime)
    }

    /// Creates a runtime around an existing document with a shared source cache.
    pub fn with_document_and_source_cache(
        document: Document,
        url: String,
        source_cache: Arc<ScriptSourceCache>,
    ) -> Result<Self, JsError> {
        let mut runtime = Self::with_document(document, url)?;
        runtime.source_cache = source_cache;
        Ok(runtime)
    }

    /// Handle to the normalized-source cache shared with other realms.
    pub fn script_source_cache(&self) -> Arc<ScriptSourceCache> {
        Arc::clone(&self.source_cache)
    }

    /// Classic scripts parsed in this realm (cache misses).
    ///
    /// Counts both engines: the Boa realm's compiled scripts and the native
    /// realm's parsed programs share one observable contract (#1189).
    pub const fn script_parses(&self) -> u64 {
        self.script_cache
            .parses()
            .saturating_add(self.native_script_cache.parses())
    }

    /// Classic scripts served from the per-realm cache.
    pub const fn script_cache_hits(&self) -> u64 {
        self.script_cache
            .hits()
            .saturating_add(self.native_script_cache.hits())
    }

    /// Number of compiled scripts retained by this realm.
    pub const fn script_cache_len(&self) -> usize {
        self.script_cache.len() + self.native_script_cache.len()
    }

    /// Bytes of normalized source retained by this realm's compiled-script cache.
    pub const fn script_cache_bytes(&self) -> usize {
        self.script_cache.bytes() + self.native_script_cache.bytes()
    }

    /// Drops this realm's compiled scripts, forcing the next `eval` to parse again.
    pub fn clear_script_cache(&mut self) {
        self.script_cache.clear();
        self.native_script_cache.clear();
    }
}
