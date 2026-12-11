//! WHATWG HTML §4.12.1 «prepare the script element»: a `<script>` created by script is run
//! by the insertion steps, not by the parser.
//!
//! The runtime owns no network, so it only records the request; the host resolves `src`,
//! fetches the text and evaluates it. These tests pin the contract the host relies on:
//! a connected insertion queues exactly one request per element, a detached one queues
//! nothing, and `nomodule` is never queued.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::JsRuntime;

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "dynamic_scripts.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

/// A connected `<script src>` insertion becomes one pending request, with the `src` as
/// written (the host resolves it, since URL parsing lives there).
#[test]
fn inserting_a_connected_script_queues_one_request() {
    let mut runtime = JsRuntime::new().expect("runtime");
    eval(
        &mut runtime,
        "var s = document.createElement('script');
         s.src = 'late.js';
         document.body.appendChild(s);",
    );
    let pending = runtime.take_pending_scripts();
    assert_eq!(pending.len(), 1, "one inserted script is one request");
    assert_eq!(pending[0].src.as_deref(), Some("late.js"));
    assert!(!pending[0].is_module);
    assert!(
        runtime.take_pending_scripts().is_empty(),
        "draining the queue empties it"
    );
}

/// The same element inserted twice runs once: the element keeps its "already started" flag.
#[test]
fn reinserting_a_script_does_not_queue_it_again() {
    let mut runtime = JsRuntime::new().expect("runtime");
    eval(
        &mut runtime,
        "var s = document.createElement('script');
         s.textContent = 'globalThis.ran = (globalThis.ran || 0) + 1;';
         document.body.appendChild(s);
         document.body.removeChild(s);
         document.body.appendChild(s);",
    );
    let pending = runtime.take_pending_scripts();
    assert_eq!(pending.len(), 1, "a started script is never prepared again");
    assert!(
        pending[0].src.is_none(),
        "an inline script carries its text"
    );
    assert_eq!(
        pending[0].text,
        "globalThis.ran = (globalThis.ran || 0) + 1;"
    );
}

/// A detached `<script>` runs when it becomes connected, not when it is created.
#[test]
fn a_detached_script_is_not_queued() {
    let mut runtime = JsRuntime::new().expect("runtime");
    eval(
        &mut runtime,
        "var s = document.createElement('script');
         s.src = 'later.js';",
    );
    assert!(
        runtime.take_pending_scripts().is_empty(),
        "creating a script element does not prepare it"
    );
}

/// WHATWG HTML §4.12.1 step 9: `nomodule` marks a fallback for engines without module
/// support, and this one evaluates modules, so the element never runs.
#[test]
fn nomodule_scripts_are_never_queued() {
    let mut runtime = JsRuntime::new().expect("runtime");
    eval(
        &mut runtime,
        "var s = document.createElement('script');
         s.src = 'legacy.js';
         s.setAttribute('nomodule', '');
         document.body.appendChild(s);",
    );
    assert!(runtime.take_pending_scripts().is_empty());
}

/// `type="module"` is reported so the host can evaluate the file as a module graph root.
#[test]
fn module_scripts_are_flagged() {
    let mut runtime = JsRuntime::new().expect("runtime");
    eval(
        &mut runtime,
        "var s = document.createElement('script');
         s.type = 'module';
         s.src = 'app.js';
         document.head.appendChild(s);",
    );
    let pending = runtime.take_pending_scripts();
    assert_eq!(pending.len(), 1, "a module script is one request");
    assert!(pending[0].is_module, "type=module is reported to the host");
}

/// `document.currentScript` is the inserting element while the host evaluates it, so a
/// bundle that reads its own URL keeps working.
#[test]
fn the_host_can_mark_the_inserted_script_as_current() {
    let mut runtime = JsRuntime::new().expect("runtime");
    eval(
        &mut runtime,
        "var s = document.createElement('script');
         s.textContent = '1';
         document.body.appendChild(s);",
    );
    let pending = runtime.take_pending_scripts();
    runtime.set_current_script(Some(pending[0].node));
    assert_eq!(
        eval(&mut runtime, "document.currentScript.tagName"),
        "SCRIPT",
        "the host marks the inserted element as currentScript while it runs"
    );
    runtime.set_current_script(None);
    assert_eq!(eval(&mut runtime, "String(document.currentScript)"), "null");
}
