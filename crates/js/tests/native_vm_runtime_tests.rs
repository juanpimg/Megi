//! Smoke tests for the Boa-free `JsRuntime` backed by Megi's own VM.
//!
//! Runs with `cargo test -p megi-js --no-default-features --features native-vm`.

#![cfg(all(not(feature = "js"), feature = "native-vm"))]

use megi_js::{Budget, JsRuntime};

fn runtime() -> JsRuntime {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_budget(Budget::SMALL);
    runtime
}

#[test]
fn evaluates_scripts_and_keeps_globals() {
    let mut runtime = runtime();
    assert_eq!(runtime.eval("1 + 2", "t.js").unwrap(), "3");
    runtime.eval("globalThis.total = 5;", "t.js").unwrap();
    assert_eq!(runtime.eval("total + 1", "t.js").unwrap(), "6");
}

#[test]
fn mutates_the_document() {
    let mut runtime = runtime();
    runtime
        .eval("var p = document.createElement('p');", "dom.js")
        .unwrap();
    runtime.eval("p.textContent = 'hola';", "dom.js").unwrap();
    assert_eq!(
        runtime.eval("typeof document.body", "dom.js").unwrap(),
        "object"
    );
    assert_eq!(
        runtime.eval("typeof p.appendChild", "dom.js").unwrap(),
        "function"
    );
    assert_eq!(
        runtime
            .eval("typeof document.body.getAttribute", "dom.js")
            .unwrap(),
        "function"
    );
    assert_eq!(
        runtime
            .eval("typeof document.body.appendChild", "dom.js")
            .unwrap(),
        "function"
    );
    runtime
        .eval("document.body.appendChild(p);", "dom.js")
        .unwrap();
    let document = runtime.take_document();
    let body = document.body().expect("body");
    let paragraph = document.children(body).next().expect("paragraph");
    assert_eq!(document.text_content(paragraph), "hola");
}

#[test]
fn captures_console_output() {
    let mut runtime = runtime();
    runtime.eval("console.log('hola', 42);", "c.js").unwrap();
    let entries = runtime.take_console();
    assert!(
        entries
            .iter()
            .any(|entry| entry.level == "log" && entry.message.contains("hola")),
        "{entries:?}"
    );
}

#[test]
fn runs_timers_on_the_virtual_clock() {
    let mut runtime = runtime();
    let base = runtime.advance(std::time::Duration::ZERO).unwrap();
    runtime
        .eval(
            "globalThis.fired = 0; setTimeout(function () { fired = 1; }, 10);",
            "timer.js",
        )
        .unwrap();
    runtime.run_until(base + 10).unwrap();
    assert_eq!(runtime.eval("fired", "timer.js").unwrap(), "1");
}

#[test]
fn dispatches_events_to_listeners() {
    let mut runtime = runtime();
    runtime
        .eval(
            "globalThis.clicks = 0;
             window.addEventListener('click', function () { clicks += 1; });",
            "event.js",
        )
        .unwrap();
    runtime.dispatch_simple_event(None, "click", false).unwrap();
    assert_eq!(runtime.eval("clicks", "event.js").unwrap(), "1");
}

#[test]
fn stops_infinite_loops() {
    let mut runtime = runtime();
    assert!(runtime.eval("while (true) {}", "loop.js").is_err());
}
