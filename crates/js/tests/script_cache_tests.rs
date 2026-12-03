//! Per-realm parsed-script cache.

use megi_js::JsRuntime;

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
fn a_different_source_name_does_not_share_the_entry() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let source = "globalThis.cache_runs = (globalThis.cache_runs || 0) + 1;";
    runtime.eval(source, "one.js").expect("first name");
    runtime.eval(source, "two.js").expect("second name");
    assert_eq!(runtime.script_parses(), 2);
    assert_eq!(runtime.script_cache_hits(), 0);
}
