//! Thread-safe, bounded cache of normalized classic-script source text.
//!
//! A parsed Boa [`Script`](boa_engine::Script) carries its realm and compiled code block,
//! so it cannot be moved into the next navigation's fresh `Context`. The normalized
//! source can: one WebView owns this cache, each render's `JsRuntime` borrows the same
//! `Arc`, and navigating clears it. This removes repeated preprocessing/allocation even
//! when the AST itself has to be rebuilt in the new realm.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Default entry bound for the shared normalized-source cache.
pub const DEFAULT_SOURCE_CACHE_ENTRIES: usize = 256;
/// Default source-byte bound for the shared normalized-source cache.
pub const DEFAULT_SOURCE_CACHE_BYTES: usize = 16 * 1024 * 1024;

/// One normalized source retained under an exact `(name, bytes)` identity.
#[derive(Debug)]
struct SourceEntry {
    name: String,
    source: Arc<str>,
    last_used: u64,
}

impl SourceEntry {
    /// Exact identity check; hashes only choose the bucket.
    fn matches(&self, name: &str, source: &str) -> bool {
        self.name == name && self.source.as_ref() == source
    }
}

/// Cache state behind the mutex.
#[derive(Debug)]
struct SourceCacheState {
    entries: HashMap<u64, Vec<SourceEntry>>,
    count: usize,
    bytes: usize,
    max_entries: usize,
    max_bytes: usize,
    tick: u64,
    hits: u64,
}

/// Shared cache of preprocessed script sources. Clone handles to share one cache.
#[derive(Clone, Debug)]
pub struct ScriptSourceCache {
    state: Arc<Mutex<SourceCacheState>>,
}

impl Default for ScriptSourceCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptSourceCache {
    /// Creates a cache with the default bounds.
    pub fn new() -> Self {
        Self::with_limits(DEFAULT_SOURCE_CACHE_ENTRIES, DEFAULT_SOURCE_CACHE_BYTES)
    }

    /// Creates an empty cache with explicit bounds.
    pub fn with_limits(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            state: Arc::new(Mutex::new(SourceCacheState {
                entries: HashMap::new(),
                count: 0,
                bytes: 0,
                max_entries,
                max_bytes,
                tick: 0,
                hits: 0,
            })),
        }
    }

    /// Returns the cached source for this exact name/bytes, inserting it on a miss.
    ///
    /// Oversized sources are returned as-is without being retained. A poisoned mutex is
    /// recovered with `into_inner`: the cache holds no invariant that a panic could break.
    pub fn get_or_insert(&self, name: &str, source: &str) -> Arc<str> {
        let mut state = self.lock();
        let key = cache_key(name, source);
        let next_tick = state.tick.wrapping_add(1);
        let hit = {
            let bucket = state.entries.get_mut(&key);
            bucket
                .and_then(|entries| entries.iter_mut().find(|entry| entry.matches(name, source)))
                .map(|entry| {
                    entry.last_used = next_tick;
                    Arc::clone(&entry.source)
                })
        };
        if let Some(source) = hit {
            state.tick = next_tick;
            state.hits = state.hits.saturating_add(1);
            return source;
        }

        let owned: Arc<str> = Arc::from(source);
        if state.max_entries == 0 || source.len() > state.max_bytes {
            return owned;
        }
        while state.count >= state.max_entries || state.bytes + source.len() > state.max_bytes {
            if !evict_least_recently_used(&mut state) {
                break;
            }
        }
        state.tick = next_tick;
        state.entries.entry(key).or_default().push(SourceEntry {
            name: name.to_owned(),
            source: Arc::clone(&owned),
            last_used: next_tick,
        });
        state.bytes += source.len();
        state.count += 1;
        owned
    }

    /// Drops every cached source. Hit counters survive so callers can observe reuse.
    pub fn clear(&self) {
        let mut state = self.lock();
        state.entries.clear();
        state.count = 0;
        state.bytes = 0;
    }

    /// Number of source entries currently retained.
    pub fn len(&self) -> usize {
        self.lock().count
    }

    /// Whether the cache currently holds no source entries.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Bytes of source text currently retained.
    pub fn bytes(&self) -> usize {
        self.lock().bytes
    }

    /// Total exact hits since the cache was created.
    pub fn hits(&self) -> u64 {
        self.lock().hits
    }

    /// Locks the shared state, recovering from a panic in an earlier caller.
    fn lock(&self) -> MutexGuard<'_, SourceCacheState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Removes the least recently used entry from the hash buckets.
fn evict_least_recently_used(state: &mut SourceCacheState) -> bool {
    let mut oldest: Option<(u64, usize, u64)> = None;
    for (&key, entries) in &state.entries {
        for (index, entry) in entries.iter().enumerate() {
            if oldest.is_none_or(|(_, _, stamp)| entry.last_used < stamp) {
                oldest = Some((key, index, entry.last_used));
            }
        }
    }
    let Some((key, index, _)) = oldest else {
        return false;
    };
    let entries = state.entries.get_mut(&key).expect("oldest bucket exists");
    let removed = entries.remove(index);
    if entries.is_empty() {
        state.entries.remove(&key);
    }
    state.bytes = state.bytes.saturating_sub(removed.source.len());
    state.count = state.count.saturating_sub(1);
    true
}

/// Hash of the exact identity; the entry itself verifies name and bytes.
fn cache_key(name: &str, source: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut hasher);
    source.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_order_is_updated_by_hits() {
        let cache = ScriptSourceCache::with_limits(2, 1024);
        cache.get_or_insert("a.js", "aaaa");
        cache.get_or_insert("b.js", "bbbb");
        assert_eq!(cache.get_or_insert("a.js", "aaaa").as_ref(), "aaaa");
        cache.get_or_insert("c.js", "cccc");
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.get_or_insert("b.js", "bbbb").as_ref(), "bbbb");
        assert_eq!(cache.hits(), 1, "b survived because a was used recently");
    }
}
