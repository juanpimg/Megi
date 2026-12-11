//! M11#3 TDD tests for `window.print()`, `beforeprint`, and `afterprint` (WHATWG HTML §8.9.2).

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::runtime::JsRuntime;

#[test]
fn window_print_dispatches_beforeprint_and_afterprint_and_records_request() {
    let mut rt = JsRuntime::new().expect("runtime");
    let order = rt
        .eval(
            "
            var events = [];
            window.addEventListener('beforeprint', function() { events.push('before'); });
            window.addEventListener('afterprint', function() { events.push('after'); });
            window.print();
            JSON.stringify(events);
            ",
            "window_print.js",
        )
        .expect("eval window.print()");
    assert_eq!(order, "[\"before\",\"after\"]");
    assert_eq!(rt.print_requests(), 1);
}
