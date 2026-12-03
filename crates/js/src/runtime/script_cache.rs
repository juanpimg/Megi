//! Per-realm cache of parsed classic scripts.
//!
//! A render can evaluate the same bundle more than once (dynamic scripts, retries, a
//! page replaying its bootstrap). Boa's [`Script`] keeps the compiled code block, so a
//! hash hit skips tokenizing, parsing and compiling again. The cache verifies the exact
//! source name and text before reusing an entry, so a hash collision is harmless.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::Path;

use boa_engine::{Context, JsResult, JsValue, Script, Source};

/// Upper bounds for the per-realm parsed-script cache.
const MAX_ENTRIES: usize = 256;
const MAX_BYTES: usize = 16 * 1024 * 1024;

/// One cached script plus the exact source used to verify a hash hit.
struct CachedScript {
    name: String,
    source: String,
    script: Script,
}

/// Parsed-script cache owned by one realm.
pub(crate) struct ScriptCache {
    entries: HashMap<u64, Vec<CachedScript>>,
    bytes: usize,
    parses: u64,
    hits: u64,
}

impl ScriptCache {
    /// Creates an empty cache.
    pub(crate) fn new() -> Self {
        Self {
            entries: HashMap::new(),
            bytes: 0,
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
        if let Some(entry) = self.entries.get(&key).and_then(|entries| {
            entries
                .iter()
                .find(|entry| entry.name == name && entry.source == source)
        }) {
            self.hits = self.hits.saturating_add(1);
            return entry.script.evaluate(context);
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

    /// Classic scripts served from the cache.
    pub(crate) const fn hits(&self) -> u64 {
        self.hits
    }

    /// Retains a parsed script, clearing the cache first when a bound is reached.
    fn remember(&mut self, key: u64, name: &str, source: &str, script: &Script) {
        if source.len() > MAX_BYTES {
            return;
        }
        if self.entries.len() >= MAX_ENTRIES || self.bytes + source.len() > MAX_BYTES {
            self.entries.clear();
            self.bytes = 0;
        }
        self.bytes += source.len();
        self.entries.entry(key).or_default().push(CachedScript {
            name: name.to_owned(),
            source: source.to_owned(),
            script: script.clone(),
        });
    }
}

/// Hash of the source name and text used to index the cache.
fn key(name: &str, source: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut hasher);
    source.hash(&mut hasher);
    hasher.finish()
}
