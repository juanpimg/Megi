//! `CSS.escape()` serialization (CSSOM §3.1 "serialize an identifier").
//!
//! GitHub's instrumentation builds a selector with it: `document.querySelector(
//!   `react-app[app-name="${CSS.escape(e)}"]`)` in `chunk-36493` (the `ee` frame of the
//!   `TypeError: not a callable function` seen on github.com). Without the method every
//!   caller aborts before touching the DOM, so the whole analytics path dies silently.
//!
//! The expected strings below are the spec's own algorithm applied by hand, not a snapshot
//! of our output: CSSOM §3.1 escapes NULL, control characters, a leading digit, a lone `-`,
//! a `-` followed by a digit, and anything outside `[0-9A-Za-z_-]` or U+0080 and above.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::{Budget, JsRuntime};

fn runtime() -> JsRuntime {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_budget(Budget::default());
    runtime
}

fn escape(value: &str) -> String {
    // Pass the string as code points so no JS literal escaping can hide a NUL or a control.
    let points: Vec<String> = value.chars().map(|c| (c as u32).to_string()).collect();
    let script = format!(
        "String(CSS.escape(String.fromCharCode({})))",
        points.join(",")
    );
    runtime()
        .eval(&script, "escape.js")
        .unwrap_or_else(|error| panic!("CSS.escape({value:?}) threw: {error}"))
}

#[test]
fn escape_keeps_identifier_characters() {
    assert_eq!(escape("a#b"), "a\\#b");
    assert_eq!(escape("a b"), "a\\ b");
    assert_eq!(escape("_a-1"), "_a-1");
    assert_eq!(escape("é"), "é");
    assert_eq!(escape(""), "");
}

#[test]
fn escape_handles_leading_digits_and_dashes() {
    assert_eq!(escape("0a"), "\\30 a");
    assert_eq!(escape("-1a"), "-\\31 a");
    assert_eq!(escape("-"), "\\-");
}

#[test]
fn escape_replaces_null_and_escapes_controls() {
    assert_eq!(escape("\u{0}"), "\u{fffd}");
    assert_eq!(escape("\u{7f}"), "\\7f ");
    assert_eq!(escape("a\u{1}b"), "a\\1 b");
}
