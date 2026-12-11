//! `reportError` — the window global of WHATWG HTML §8.1.3.7.6 ("report an exception").
//!
//! GitHub's feature-detection helper wraps a probe in `try { ... } catch (e) {
//! reportError(e); return false; }`. With the binding missing the `catch` itself
//! throws `ReferenceError: reportError is not defined`, so a recoverable probe
//! failure becomes a rejected module graph and the whole bundle stops. The global
//! must exist, must not re-throw, must return `undefined`, and the reported
//! exception must stay observable (our console buffer is the deterministic sink).

#![cfg(feature = "js")]

use megi_js::runtime::JsRuntime;

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "report_error.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

#[test]
fn report_error_is_a_window_function() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(eval(&mut runtime, "typeof reportError"), "function");
    assert_eq!(eval(&mut runtime, "typeof window.reportError"), "function");
}

#[test]
fn report_error_reports_and_returns_undefined() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(&mut runtime, "String(reportError(new TypeError('boom')))"),
        "undefined"
    );
    let entries = runtime.take_console();
    assert_eq!(entries.len(), 1, "one entry: {entries:?}");
    assert_eq!(entries[0].level, "error");
    assert!(
        entries[0].message_str().contains("boom"),
        "message keeps the reported exception: {}",
        entries[0].message_str()
    );
}

#[test]
fn report_error_keeps_the_script_running() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "let reached = false; try { throw new RangeError('probe'); } catch (e) { \
             reportError(e); reached = true; } String(reached)"
        ),
        "true"
    );
}
