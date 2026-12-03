//! Process-local shared HTTP cache for reusing fresh subresource responses across `ResourceLoader`s.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::{CachedEntry, MAX_CACHE_BYTES, MAX_CACHE_ENTRIES, ResourceLoader};

#[derive(Default, Debug)]
struct SharedCacheState {
    entries: HashMap<String, CachedEntry>,
    bytes: usize,
}

/// Thread-safe, bounded HTTP response cache shared across renders inside a [`megi_render::RenderCache`].
#[derive(Clone, Default, Debug)]
pub struct SharedHttpCache {
    inner: Arc<Mutex<SharedCacheState>>,
}

impl SharedHttpCache {
    /// Creates an empty shared cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of stored URL entries.
    pub fn len(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .entries
            .len()
    }

    /// Returns `true` when no entries are stored.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Drops all cached responses.
    pub fn clear(&self) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        guard.entries.clear();
        guard.bytes = 0;
    }
}

impl ResourceLoader {
    /// Imports fresh entries from `shared` into this loader's HTTP cache.
    pub fn import_shared_cache(&mut self, shared: &SharedHttpCache) {
        let Some(cache) = self.cache.as_mut() else {
            return;
        };
        let guard = shared
            .inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        for (key, entry) in &guard.entries {
            if !entry.is_fresh() || cache.contains_key(key) {
                continue;
            }
            let payload_len = entry.resource.bytes.len();
            if cache.len() >= MAX_CACHE_ENTRIES || self.cache_bytes + payload_len > MAX_CACHE_BYTES
            {
                break;
            }
            self.cache_bytes += payload_len;
            cache.insert(key.clone(), entry.clone());
        }
    }

    /// Exports fresh entries from this loader's HTTP cache back into `shared`.
    pub fn export_shared_cache(&self, shared: &SharedHttpCache) {
        let Some(cache) = self.cache.as_ref() else {
            return;
        };
        let mut guard = shared
            .inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        for (key, entry) in cache {
            if !entry.is_fresh() {
                continue;
            }
            let payload_len = entry.resource.bytes.len();
            if payload_len > MAX_CACHE_BYTES {
                continue;
            }
            if let Some(prev) = guard.entries.get(key)
                && Arc::ptr_eq(&prev.resource, &entry.resource)
            {
                continue;
            }
            while guard.entries.len() >= MAX_CACHE_ENTRIES
                || guard.bytes + payload_len > MAX_CACHE_BYTES
            {
                let Some(evict_key) = guard.entries.keys().next().cloned() else {
                    break;
                };
                if let Some(removed) = guard.entries.remove(&evict_key) {
                    guard.bytes = guard.bytes.saturating_sub(removed.resource.bytes.len());
                }
            }
            if let Some(replaced) = guard.entries.insert(key.clone(), entry.clone()) {
                guard.bytes = guard.bytes.saturating_sub(replaced.resource.bytes.len());
            }
            guard.bytes += payload_len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Url;

    #[test]
    fn shared_http_cache_round_trips_fresh_entries_between_loaders() {
        let dir = std::env::temp_dir().join(format!("megi-shared-http-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file_path = dir.join("app.js");
        std::fs::write(&file_path, b"console.log(1);").expect("write fixture");
        let url = Url::parse(&format!("file://{}", file_path.display())).expect("file url");

        let shared = SharedHttpCache::new();
        let mut loader1 = ResourceLoader::new();
        let res1 = loader1.load(&url).expect("first load");
        assert_eq!(res1.bytes, b"console.log(1);");
        loader1.export_shared_cache(&shared);
        assert_eq!(shared.len(), 1);

        let _ = std::fs::remove_file(&file_path);
        let mut loader2 = ResourceLoader::new();
        loader2.import_shared_cache(&shared);
        let res2 = loader2.load(&url).expect("cached load after file deleted");
        assert_eq!(res2.bytes, b"console.log(1);");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
