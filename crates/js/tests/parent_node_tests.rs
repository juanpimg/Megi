#![cfg(feature = "js")]

//! `ParentNode.firstElementChild` (WHATWG DOM §4.2.6 "Mixin ParentNode").
//!
//! github.com's `core-de8e12660f6e97e8.js:2:113641` defines
//! `function tw(){!document.firstElementChild.classList.contains("js-skip-scroll-target-into-view")…}`,
//! which the scroll handler calls on every scroll event. The accessor was absent from both
//! the `document` host object and the shared node wrapper, so the read produced `undefined`
//! and the native property lookup on it aborted with
//! `TypeError: cannot convert 'null' or 'undefined' to object`.
//!
//! The expected values come from the spec algorithm — "return the first child that is an
//! element; otherwise null" — not from a snapshot of our output.

use megi_js::{Budget, JsRuntime};

fn runtime() -> JsRuntime {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_budget(Budget::SMALL);
    runtime
}

#[test]
fn document_first_element_child_is_the_root_element() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "[document.firstElementChild === document.documentElement,
          document.firstElementChild && document.firstElementChild.tagName].join('|')",
        "t",
    );
    assert!(out.is_ok(), "{:?}", out.err());
    assert_eq!(out.unwrap(), "true|HTML");
}

#[test]
fn first_element_child_skips_non_element_children() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "var root = document.documentElement;
         root.insertBefore(document.createTextNode('gap'), root.firstChild);
         var body = document.body;
         body.insertBefore(document.createComment('gap'), body.firstChild);
         [
           document.firstElementChild === root,
           root.firstElementChild && root.firstElementChild.tagName,
           body.firstElementChild === null,
           document.createDocumentFragment().firstElementChild === null
         ].join('|')",
        "t",
    );
    assert!(out.is_ok(), "{:?}", out.err());
    assert_eq!(out.unwrap(), "true|HEAD|true|true");
}

/// The exact expression from the github chunk: reading `classList` off the accessor must
/// not throw, and the guard must evaluate to `false` while the class is absent.
#[test]
fn github_scroll_guard_reads_class_list_without_throwing() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "!document.firstElementChild.classList.contains('js-skip-scroll-target-into-view')",
        "t",
    );
    assert!(out.is_ok(), "{:?}", out.err());
    assert_eq!(out.unwrap(), "true");
}
