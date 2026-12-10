//! Per-realm cache of parsed scripts for the native engine (#1189).
//!
//! `megi-js-native` parses a source string on every `eval`. Renders repeat the same
//! bundle (dynamic scripts, retries, a page replaying its bootstrap), so the parsed
//! [`Program`] is retained here keyed by source name and text, mirroring the Boa
//! [`ScriptCache`](super::script_cache::ScriptCache) accounting: the same `parses` /
//! `hits` counters feed [`crate::JsRuntime::script_parses`] and
//! [`crate::JsRuntime::script_cache_hits`] regardless of which engine ran the script.
//!
//! Entries are bounded by count and source bytes and evicted least-recently-used.
//! The cache is realm-local: a `Program` is plain owned data, but a realm's globals
//! are not, so only the normalized source is shared across realms through
//! [`ScriptSourceCache`](crate::ScriptSourceCache).

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use megi_js_native::{ParseError, Program};

/// Upper bounds for the per-realm parsed-script cache.
const MAX_ENTRIES: usize = 256;
const MAX_ENTRY_BYTES: usize = 512 * 1024;
const MAX_BYTES: usize = 16 * 1024 * 1024;

/// One cached program plus the exact source used to verify a hash hit.
struct CachedProgram {
    name: String,
    source: String,
    program: Program,
    last_used: u64,
}

/// Parsed-script cache for the native realm.
pub(crate) struct NativeScriptCache {
    entries: HashMap<u64, Vec<CachedProgram>>,
    count: usize,
    bytes: usize,
    max_entries: usize,
    max_bytes: usize,
    tick: u64,
    parses: u64,
    hits: u64,
}

impl NativeScriptCache {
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

    /// Returns the parsed program for `source`, parsing and retaining it on a miss.
    ///
    /// A parse error is returned without touching the cache: the caller decides
    /// whether to fall back to Boa.
    pub(crate) fn get_or_parse(
        &mut self,
        name: &str,
        source: &str,
    ) -> Result<&Program, ParseError> {
        let key = key(name, source);
        let next_tick = self.tick.wrapping_add(1);
        let hit = {
            let bucket = self.entries.get_mut(&key);
            bucket
                .and_then(|entries| entries.iter_mut().find(|entry| entry.matches(name, source)))
                .map(|entry| {
                    entry.last_used = next_tick;
                })
        };
        if hit.is_some() {
            self.tick = next_tick;
            self.hits = self.hits.saturating_add(1);
        } else {
            let program = megi_js_native::parse_program(source)?;
            self.parses = self.parses.saturating_add(1);
            let retainable =
                self.max_entries > 0 && source.len() <= self.max_bytes.min(MAX_ENTRY_BYTES);
            if retainable {
                self.remember(key, name, source, program);
            } else {
                // Oversize for every cap: retain as the sole entry (soft
                // cap) instead of declining and panicking on lookup below.
                self.entries.clear();
                self.count = 0;
                self.bytes = source.len();
                self.tick = next_tick;
                self.count = 1;
                self.entries.entry(key).or_default().push(CachedProgram {
                    name: name.to_owned(),
                    source: source.to_owned(),
                    program,
                    last_used: next_tick,
                });
            }
        }
        let bucket = self.entries.get(&key).expect("entry retained or hit");
        let entry = bucket
            .iter()
            .find(|entry| entry.matches(name, source))
            .expect("entry retained or hit");
        Ok(&entry.program)
    }

    /// Parsed scripts (cache misses) in this realm.
    pub(crate) const fn parses(&self) -> u64 {
        self.parses
    }

    /// Scripts served from the cache.
    pub(crate) const fn hits(&self) -> u64 {
        self.hits
    }

    /// Number of parsed programs currently retained.
    pub(crate) const fn len(&self) -> usize {
        self.count
    }

    /// Bytes of source text currently retained.
    pub(crate) const fn bytes(&self) -> usize {
        self.bytes
    }

    /// Drops every retained program. Counters survive so callers can observe the effect.
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.count = 0;
        self.bytes = 0;
    }

    /// Retains a parsed program, evicting the least recently used entries when needed.
    fn remember(&mut self, key: u64, name: &str, source: &str, program: Program) {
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
        self.entries.entry(key).or_default().push(CachedProgram {
            name: name.to_owned(),
            source: source.to_owned(),
            program,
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

impl CachedProgram {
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
    fn oversize_source_is_returned_without_panicking() {
        // A source larger than every cap must still parse and return;
        // it is retained as the sole entry (soft cap) instead of
        // panicking on the lookup after `remember` declined it.
        let mut cache = NativeScriptCache::with_limits(4, 16);
        let source = "/* a comment long enough to exceed the byte cap */ var a = 1;";
        let program = cache
            .get_or_parse("big.js", source)
            .expect("oversize parses");
        assert_eq!(program.body.len(), 1);
        // Second call hits the retained entry rather than panicking.
        cache
            .get_or_parse("big.js", source)
            .expect("oversize second call");
        assert_eq!(cache.hits(), 1);
    }

    #[test]
    fn repeated_source_is_parsed_once() {
        let mut cache = NativeScriptCache::new();
        let source = "var a = 1;";
        cache.get_or_parse("bundle.js", source).expect("first");
        cache.get_or_parse("bundle.js", source).expect("second");
        assert_eq!(cache.parses(), 1);
        assert_eq!(cache.hits(), 1);
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn a_different_source_name_is_a_miss() {
        let mut cache = NativeScriptCache::new();
        let source = "var a = 1;";
        cache.get_or_parse("one.js", source).expect("first");
        cache.get_or_parse("two.js", source).expect("second");
        assert_eq!(cache.parses(), 2);
        assert_eq!(cache.hits(), 0);
    }

    #[test]
    fn clearing_keeps_counters_and_forces_a_reparse() {
        let mut cache = NativeScriptCache::new();
        let source = "var a = 1;";
        cache.get_or_parse("bundle.js", source).expect("first");
        cache.get_or_parse("bundle.js", source).expect("second");
        cache.clear();
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.bytes(), 0);
        cache.get_or_parse("bundle.js", source).expect("third");
        assert_eq!(cache.parses(), 2);
        assert_eq!(cache.hits(), 1);
    }

    #[test]
    fn parse_errors_are_not_retained() {
        let mut cache = NativeScriptCache::new();
        assert!(cache.get_or_parse("bad.js", "const = ;").is_err());
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.parses(), 0);
    }
}
