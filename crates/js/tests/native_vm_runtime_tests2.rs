//! Additional smoke tests for the Boa-free `JsRuntime` (split from
//! `native_vm_runtime_tests` for the per-file size cap).

#![cfg(all(not(feature = "js"), feature = "native-vm"))]

use megi_core::{Document, Namespace};
use megi_js::{Budget, JsRuntime};

fn runtime() -> JsRuntime {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_budget(Budget::SMALL);
    runtime
}

#[test]
fn dispatches_events_to_dom_nodes() {
    let mut document = Document::new();
    let html = document.create_element(Namespace::Html, "html", Vec::new());
    let body = document.create_element(Namespace::Html, "body", Vec::new());
    document.append_child(document.root(), html);
    document.append_child(html, body);
    let mut runtime = JsRuntime::with_document(document, "about:blank").unwrap();
    runtime.set_budget(Budget::SMALL);
    runtime
        .eval(
            "globalThis.clicks = 0;
             document.body.addEventListener('click', function () { clicks += 1; });",
            "node-event.js",
        )
        .unwrap();
    runtime
        .dispatch_simple_event(Some(body), "click", false)
        .unwrap();
    assert_eq!(runtime.eval("clicks", "node-event.js").unwrap(), "1");
}

#[test]
fn scopes_get_elements_by_class_name_to_descendants() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var outer = document.createElement('div');
             outer.className = 'a';
             var inner = document.createElement('span');
             inner.className = 'a b';
             outer.appendChild(inner);
             document.body.appendChild(outer);
             globalThis.byBoth = outer.getElementsByClassName('a b').length;
             globalThis.outerExcluded = outer.getElementsByClassName('a').length;",
            "classname.js",
        )
        .unwrap();
    assert_eq!(runtime.eval("byBoth", "classname.js").unwrap(), "1");
    assert_eq!(runtime.eval("outerExcluded", "classname.js").unwrap(), "1");
}
