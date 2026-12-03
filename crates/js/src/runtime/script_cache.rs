//! Per-realm cache of parsed classic scripts.
//!
//! A render can evaluate the same bundle more than once (dynamic scripts, retries, a
//! page replaying its bootstrap). Boa's [`Script`] keeps the compiled code block, so a
//! hash hit skips tokenizing, parsing and compiling again. The cache verifies the exact
//! source name and text before reusing an entry, so a hash collision is harmless.
//!
//! Entries are bounded by count and source bytes and evicted least-recently-used. The
//! cache is realm-local because Boa 0.22's `Script` stores its `Realm` and its code block
//! is tied to that realm's interner; cross-navigation reuse is handled by the separate
//! [`ScriptSourceCache`](crate::ScriptSourceCache).

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::Path;

use boa_engine::{Context, JsResult, JsValue, Script, Source};

/// Upper bounds for the per-realm parsed-script cache.
const MAX_ENTRIES: usize = 256;
const MAX_ENTRY_BYTES: usize = 512 * 1024;
const MAX_BYTES: usize = 16 * 1024 * 1024;

/// One cached script plus the exact source used to verify a hash hit.
struct CachedScript {
    name: String,
    source: String,
    script: Script,
    last_used: u64,
}

/// Parsed-script cache owned by one realm.
pub(crate) struct ScriptCache {
    entries: HashMap<u64, Vec<CachedScript>>,
    count: usize,
    bytes: usize,
    max_entries: usize,
    max_bytes: usize,
    tick: u64,
    parses: u64,
    hits: u64,
}

impl ScriptCache {
    /// Creates an empty cache with the default bounds.
    pub(crate) fn new() -> Self {
        Self::with_limits(MAX_ENTRIES, MAX_BYTES)
    }

    /// Creates an empty cache with explicit bounds (used by the size tests).
    pub(crate) fn with_limits(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            count: 0,
            bytes: 0,
            max_entries,
            max_bytes,
            tick: 0,
            parses: 0,
            hits: 0,
        }
    }

    /// Parses and evaluates `source`, reusing a compiled script on an exact hit.
    pub(crate) fn evaluate(
        &mut self,
        context: &mut Context,
        name: &str,
        source: &str,
    ) -> JsResult<JsValue> {
        let key = key(name, source);
        let next_tick = self.tick.wrapping_add(1);
        let hit = {
            let bucket = self.entries.get_mut(&key);
            bucket
                .and_then(|entries| entries.iter_mut().find(|entry| entry.matches(name, source)))
                .map(|entry| {
                    entry.last_used = next_tick;
                    entry.script.clone()
                })
        };
        if let Some(script) = hit {
            self.tick = next_tick;
            self.hits = self.hits.saturating_add(1);
            return script.evaluate(context);
        }

        let parsed = Source::from_bytes(source.as_bytes()).with_path(Path::new(name));
        let script = Script::parse(parsed, None, context)?;
        self.parses = self.parses.saturating_add(1);
        self.remember(key, name, source, &script);
        script.evaluate(context)
    }

    /// Classic scripts parsed in this realm (cache misses).
    pub(crate) const fn parses(&self) -> u64 {
        self.parses
    }

    /// Classic scripts served from the per-realm cache.
    pub(crate) const fn hits(&self) -> u64 {
        self.hits
    }

    /// Number of compiled scripts currently retained.
    pub(crate) const fn len(&self) -> usize {
        self.count
    }

    /// Bytes of source text currently retained.
    pub(crate) const fn bytes(&self) -> usize {
        self.bytes
    }

    /// Drops every compiled script. Counters survive so callers can observe the effect.
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.count = 0;
        self.bytes = 0;
    }

    /// Retains a parsed script, evicting the least recently used entries when needed.
    fn remember(&mut self, key: u64, name: &str, source: &str, script: &Script) {
        if self.max_entries == 0 || source.len() > self.max_bytes.min(MAX_ENTRY_BYTES) {
            return;
        }
        while self.count >= self.max_entries || self.bytes + source.len() > self.max_bytes {
            if !self.evict_least_recently_used() {
                return;
            }
        }
        let next_tick = self.tick.wrapping_add(1);
        self.tick = next_tick;
        self.bytes += source.len();
        self.count += 1;
        self.entries.entry(key).or_default().push(CachedScript {
            name: name.to_owned(),
            source: source.to_owned(),
            script: script.clone(),
            last_used: next_tick,
        });
    }

    /// Removes the oldest entry from the hash buckets. Returns false when empty.
    fn evict_least_recently_used(&mut self) -> bool {
        let mut oldest: Option<(u64, usize, u64)> = None;
        for (&key, entries) in &self.entries {
            for (index, entry) in entries.iter().enumerate() {
                if oldest.is_none_or(|(_, _, stamp)| entry.last_used < stamp) {
                    oldest = Some((key, index, entry.last_used));
                }
            }
        }
        let Some((key, index, _)) = oldest else {
            return false;
        };
        let entries = self.entries.get_mut(&key).expect("oldest bucket exists");
        let removed = entries.remove(index);
        if entries.is_empty() {
            self.entries.remove(&key);
        }
        self.bytes = self.bytes.saturating_sub(removed.source.len());
        self.count = self.count.saturating_sub(1);
        true
    }
}

impl CachedScript {
    /// Exact identity check: hashes index the bucket, bytes decide reuse.
    fn matches(&self, name: &str, source: &str) -> bool {
        self.name == name && self.source == source
    }
}

/// Hash of the source name and text used to index the cache.
fn key(name: &str, source: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut hasher);
    source.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn least_recently_used_entry_is_evicted_first() {
        let mut cache = ScriptCache::with_limits(2, 1024);
        let mut context = Context::default();
        let a = "globalThis.lru_a = (globalThis.lru_a || 0) + 1;";
        let b = "globalThis.lru_b = (globalThis.lru_b || 0) + 1;";
        let c = "globalThis.lru_c = (globalThis.lru_c || 0) + 1;";
        cache.evaluate(&mut context, "a.js", a).expect("a");
        cache.evaluate(&mut context, "b.js", b).expect("b");
        cache.evaluate(&mut context, "a.js", a).expect("a hit");
        cache.evaluate(&mut context, "c.js", c).expect("c");

        assert_eq!(cache.len(), 2);
        assert_eq!(cache.hits(), 1);
        cache.evaluate(&mut context, "b.js", b).expect("b reparse");
        assert_eq!(cache.parses(), 4, "b was evicted, a was kept");
        assert_eq!(cache.hits(), 1);
    }

    #[test]
    fn byte_limit_evicts_until_the_new_source_fits() {
        let mut cache = ScriptCache::with_limits(8, 24);
        let mut context = Context::default();
        let source = "globalThis.bound=1;";
        assert!(source.len() <= 24);
        for name in ["one.js", "two.js", "three.js"] {
            cache.evaluate(&mut context, name, source).expect(name);
        }
        assert_eq!(cache.len(), 1, "only the newest source fits");
        assert!(cache.bytes() <= 24);
    }

    #[test]
    fn clear_drops_entries_but_keeps_counters() {
        let mut cache = ScriptCache::new();
        let mut context = Context::default();
        let source = "globalThis.clear_cache = 1;";
        cache.evaluate(&mut context, "a.js", source).expect("eval");
        cache.clear();
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.bytes(), 0);
        assert_eq!(cache.parses(), 1);
    }
}
