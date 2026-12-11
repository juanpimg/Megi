//! WHATWG DOM §2.5: DOMException has its own interface, legacy code and constants.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::runtime::JsRuntime;

#[test]
fn dom_exception_exposes_name_code_and_constants() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var e = new DOMException('boom', 'AbortError');
             String([e instanceof DOMException, e instanceof Error, e.name, e.code,
                     DOMException.ABORT_ERR, e.ABORT_ERR, String(e)].join('|'));",
            "dom-exception.js",
        )
        .expect("eval");
    assert_eq!(
        out, "true|true|AbortError|20|20|20|AbortError: boom",
        "DOMException interface: {out}"
    );
}

#[test]
fn dom_exception_defaults_and_error_mapping() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var plain = new DOMException('x');
             var quota = new DOMException('full', 'QuotaExceededError');
             String([plain.name, plain.code, quota.code, DOMException.QUOTA_EXCEEDED_ERR].join('|'));",
            "dom-exception-defaults.js",
        )
        .expect("eval");
    assert_eq!(out, "Error|0|22|22", "defaults/code mapping: {out}");
}
