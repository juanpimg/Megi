#![cfg(all(feature = "js", feature = "boa-tests"))]

//! HTML §7.3.3: `Window` is a global interface and the realm's global is its instance.

use megi_js::{Budget, JsRuntime};

#[test]
fn window_is_a_global_interface_and_the_global_object_is_an_instance() {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_budget(Budget::SMALL);

    assert_eq!(
        runtime.eval("typeof Window", "window.js").expect("typeof"),
        "function"
    );
    assert_eq!(
        runtime
            .eval("String(window instanceof Window)", "window.js")
            .expect("instanceof"),
        "true"
    );
    assert_eq!(
        runtime
            .eval(
                "String(Window.prototype instanceof EventTarget)",
                "window.js"
            )
            .expect("prototype chain"),
        "true"
    );
    assert!(
        runtime.eval("new Window()", "window.js").is_err(),
        "Window has an illegal constructor"
    );
}

#[test]
fn wheel_event_is_a_global_constructor_with_deltas() {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_budget(Budget::SMALL);
    let out = runtime
        .eval(
            "var w = new WheelEvent('wheel', {deltaY: 120, deltaMode: 0});
             [typeof WheelEvent, String(w instanceof Event), String(w.deltaY), String(w.deltaMode)].join('|')",
            "wheel.js",
        )
        .expect("WheelEvent");
    assert_eq!(out, "function|true|120|0");
}

#[test]
fn element_prototype_still_has_attach_shadow_after_the_window_chain() {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_budget(Budget::SMALL);
    assert_eq!(
        runtime
            .eval("typeof Element.prototype.attachShadow", "shadow.js")
            .expect("attachShadow type"),
        "function"
    );
    let out = runtime
        .eval(
            "var host = document.createElement('div');
             var root = host.attachShadow({mode:'open'});
             [String(root instanceof ShadowRoot), String(root.host === host)].join('|')",
            "shadow.js",
        )
        .expect("attachShadow");
    assert_eq!(out, "true|true");
}
