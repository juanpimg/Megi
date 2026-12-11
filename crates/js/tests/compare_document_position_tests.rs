//! `Document.compareDocumentPosition` is `Node.compareDocumentPosition`.
//!
//! WHATWG DOM §4.9 (`Node.compareDocumentPosition(other)`): the operation compares the
//! **receiver** node with another node and returns a bitmask. `Document` is a node, so the
//! function installed on the `document` object compares the document node itself with its
//! single argument — it is not a two-node helper.
//!
//! WebIDL §3.7.5 («Operations»): an operation object's `length` is the number of arguments
//! its IDL declaration requires, so `document.compareDocumentPosition.length` is 1 exactly
//! like `element.compareDocumentPosition.length`.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::JsRuntime;

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "compare_document_position.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

/// DOM §4.9 + WebIDL §3.7.5: one required argument on every node interface, `Document`
/// included, and the result must be a bitmask for the document/element pair.
#[test]
fn compare_document_position_arity_is_one_everywhere() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var el = document.createElement('div');
                 return [document.compareDocumentPosition.length,
                         el.compareDocumentPosition.length,
                         typeof document.compareDocumentPosition(el)].join('|');
             })()"
        ),
        "1|1|number",
        "DOM §4.9 + WebIDL §3.7.5: compareDocumentPosition takes one required argument"
    );
}

/// DOM §4.9: the document node contains every element reachable from it, so a connected
/// element is reported as `CONTAINED_BY` (16) | `FOLLOWING` (4) relative to the document.
#[test]
fn document_compares_the_document_node_with_its_argument() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var el = document.createElement('div');
                 document.documentElement.appendChild(el);
                 var detached = document.createElement('span');
                 return [document.compareDocumentPosition(el),
                         document.compareDocumentPosition(el) & 16,
                         document.compareDocumentPosition(detached) & 1].join('|');
             })()"
        ),
        "20|16|1",
        "DOM §4.9: the receiver is the document node"
    );
}
