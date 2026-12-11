#![cfg(feature = "js")]

//! Per-realm parsed-script cache and cross-navigation normalized-source cache.

use std::sync::Arc;

use megi_js::{JsRuntime, ScriptSourceCache};

#[test]
fn evaluating_the_same_source_twice_reuses_the_parsed_script() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let source = "globalThis.cache_runs = (globalThis.cache_runs || 0) + 1;";
    runtime.eval(source, "bundle.js").expect("first eval");
    runtime.eval(source, "bundle.js").expect("second eval");

    assert_eq!(runtime.script_parses(), 1, "the second eval is a cache hit");
    assert_eq!(runtime.script_cache_hits(), 1);
    assert_eq!(
        runtime
            .eval("globalThis.cache_runs", "probe.js")
            .expect("probe"),
        "2",
        "both evaluations still run"
    );
}

#[test]
fn the_same_source_shares_the_entry_regardless_of_name() {
    // The native compiled-script cache keys on source text (chunks do
    // not embed the realm name), unlike the former Boa (name, source) key.
    let mut runtime = JsRuntime::new().expect("runtime");
    let source = "globalThis.cache_runs = (globalThis.cache_runs || 0) + 1;";
    runtime.eval(source, "one.js").expect("first name");
    runtime.eval(source, "two.js").expect("second name");
    assert_eq!(runtime.script_parses(), 1);
    assert_eq!(runtime.script_cache_hits(), 1);
}

#[test]
fn clearing_the_parsed_script_cache_forces_a_reparse() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let source = "globalThis.cache_clears = (globalThis.cache_clears || 0) + 1;";
    runtime.eval(source, "bundle.js").expect("first eval");
    runtime.eval(source, "bundle.js").expect("second eval");
    assert_eq!(runtime.script_cache_len(), 1);
    assert!(runtime.script_cache_bytes() >= source.len());

    runtime.clear_script_cache();
    assert_eq!(runtime.script_cache_len(), 0);
    assert_eq!(runtime.script_cache_bytes(), 0);

    runtime.eval(source, "bundle.js").expect("third eval");
    assert_eq!(
        runtime.script_parses(),
        2,
        "clear() drops the compiled script"
    );
    assert_eq!(runtime.script_cache_hits(), 1);
}

#[test]
fn shared_source_cache_survives_a_new_realm() {
    let shared = Arc::new(ScriptSourceCache::new());
    let source = "globalThis.shared_source_runs = (globalThis.shared_source_runs || 0) + 1;";

    let mut first = JsRuntime::with_script_source_cache(Arc::clone(&shared)).expect("first realm");
    first.eval(source, "bundle.js").expect("first eval");
    assert_eq!(shared.len(), 1);

    let mut second =
        JsRuntime::with_script_source_cache(Arc::clone(&shared)).expect("second realm");
    second.eval(source, "bundle.js").expect("second eval");

    assert_eq!(
        shared.len(),
        1,
        "the same name and bytes reuse one source entry"
    );
    assert_eq!(
        shared.hits(),
        1,
        "the second realm hits the shared source cache"
    );
    // Boa's compiled Script is realm-bound: only the normalized source is shared.
    assert_eq!(first.script_parses(), 1);
    assert_eq!(second.script_parses(), 1);
    assert_eq!(second.script_cache_hits(), 0);

    shared.clear();
    assert_eq!(shared.len(), 0);
    assert_eq!(shared.bytes(), 0);
}

#[test]
fn different_source_bytes_do_not_collide_in_the_shared_cache() {
    let shared = Arc::new(ScriptSourceCache::new());
    shared.get_or_insert("bundle.js", "globalThis.a = 1;");
    shared.get_or_insert("bundle.js", "globalThis.b = 2;");
    assert_eq!(shared.len(), 2, "source bytes are part of the cache key");
    assert_eq!(shared.hits(), 0);
}

#[test]
fn shared_source_cache_respects_entry_and_byte_limits() {
    let by_entries = ScriptSourceCache::with_limits(2, 1024);
    by_entries.get_or_insert("a.js", "aaaaaaaaaaaa");
    by_entries.get_or_insert("b.js", "bbbbbbbbbbbb");
    by_entries.get_or_insert("c.js", "cccccccccccc");
    assert_eq!(by_entries.len(), 2, "the entry limit is respected");
    assert_eq!(by_entries.bytes(), 24);
    by_entries.get_or_insert("oversize.js", "x".repeat(1025).as_str());
    assert_eq!(by_entries.len(), 2, "oversized sources are never retained");
    assert_eq!(by_entries.bytes(), 24);

    let by_bytes = ScriptSourceCache::with_limits(8, 24);
    by_bytes.get_or_insert("a.js", "aaaaaaaaaaaa");
    by_bytes.get_or_insert("b.js", "bbbbbbbbbbbb");
    by_bytes.get_or_insert("c.js", "cccccccccccc");
    assert_eq!(
        by_bytes.len(),
        2,
        "the byte bound evicts before overflowing"
    );
    assert_eq!(by_bytes.bytes(), 24, "the byte limit is respected");
}
