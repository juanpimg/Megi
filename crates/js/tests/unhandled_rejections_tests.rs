//! Unhandled promise rejections — ECMA-262 §27.2.1.6.2 (`HostPromiseRejectionTracker`)
//! and WHATWG HTML §8.1.6.3 (report the exception at the microtask checkpoint).
//!
//! The measured symptom: GitHub's landing bundle reveals its hero from inside an
//! `async` IIFE (`await document.fonts.ready; … SplitText.create(…)`). When anything in
//! that continuation throws, the rejection is nobody's business today — the engine
//! captured `console_errors: 0` and the band `y200-700` stayed at 0.00 % ink. A host
//! that tracks `[[PromiseIsHandled]]` turns that into an observable `console.error`
//! entry (which the renderer mirrors as `warning: console.error: …`).

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::JsRuntime;

fn runtime() -> JsRuntime {
    JsRuntime::new().expect("runtime")
}

fn eval(runtime: &mut JsRuntime, source: &str) {
    runtime
        .eval(source, "unhandled.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"));
}

fn console(runtime: &mut JsRuntime) -> Vec<String> {
    runtime
        .take_console()
        .into_iter()
        .map(|entry| format!("{}: {}", entry.level, entry.message_str()))
        .collect()
}

#[test]
fn a_rejected_await_is_reported_at_the_checkpoint() {
    let mut runtime = runtime();
    eval(
        &mut runtime,
        "async function boom() { await null; throw new TypeError('split failed'); } \
         boom();",
    );
    assert!(
        console(&mut runtime).is_empty(),
        "nothing is reported before the checkpoint runs"
    );
    runtime.run_microtasks().expect("microtasks");
    let entries = console(&mut runtime);
    assert!(
        entries
            .iter()
            .any(|entry| entry.starts_with("error: Uncaught (in promise) TypeError: split failed")),
        "expected an unhandled rejection report, got {entries:?}"
    );
}

#[test]
fn a_late_catch_suppresses_the_report() {
    let mut runtime = runtime();
    eval(
        &mut runtime,
        "var rejected = Promise.reject(new Error('nobody yet'));",
    );
    // The handler is attached in the same task but after the rejection: ECMA-262
    // §27.2.1.6.2 fires `Handle`, so the checkpoint must stay quiet.
    eval(&mut runtime, "rejected.catch(function () {});");
    runtime.run_microtasks().expect("microtasks");
    assert!(
        console(&mut runtime).is_empty(),
        "a handled rejection is not reported"
    );
}

#[test]
fn a_canceled_unhandledrejection_event_suppresses_the_report() {
    let mut runtime = runtime();
    eval(
        &mut runtime,
        "var seen = ''; \
         addEventListener('unhandledrejection', function (event) { \
             seen = event.type; event.preventDefault(); \
         }); \
         Promise.reject(new RangeError('page owns this'));",
    );
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(
        runtime.eval("seen", "unhandled.js").expect("eval"),
        "unhandledrejection"
    );
    assert!(
        console(&mut runtime).is_empty(),
        "a canceled unhandledrejection event means the page handled the rejection"
    );
}

#[test]
fn an_unhandledrejection_listener_that_does_not_cancel_still_reaches_the_console() {
    let mut runtime = runtime();
    eval(
        &mut runtime,
        "addEventListener('unhandledrejection', function () {}); \
         Promise.reject(new Error('observed, not canceled'));",
    );
    runtime.run_microtasks().expect("microtasks");
    let entries = console(&mut runtime);
    assert!(
        entries
            .iter()
            .any(|entry| entry
                .starts_with("error: Uncaught (in promise) Error: observed, not canceled")),
        "expected a report, got {entries:?}"
    );
}
