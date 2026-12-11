#![cfg(all(feature = "js", feature = "boa-tests"))]

//! Tree-traversal mixins and accessors: `ParentNode` (WHATWG DOM §4.2.6),
//! `NonDocumentTypeChildNode` (§4.2.7), `Node.parentElement`/`Node.isSameNode`/`Node.getRootNode`
//! (§4.4) and `Attr` (§4.9).
//!
//! github.com's `core-de8e12660f6e97e8.js:2:113641` defines
//! `function tw(){!document.firstElementChild.classList.contains("js-skip-scroll-target-into-view")…}`,
//! which the scroll handler calls on every scroll event. The accessor was absent from both
//! the `document` host object and the shared node wrapper, so the read produced `undefined`
//! and the native property lookup on it aborted with
//! `TypeError: cannot convert 'null' or 'undefined' to object`. The rest of the same mixins
//! (`children`, `childElementCount`, `lastElementChild`, the element siblings,
//! `parentElement`, `isSameNode`, the `composed` option of `getRootNode`) were absent for the
//! same reason, so generic tree walkers threw on their first `undefined` collection.
//!
//! The expected values come from the spec algorithms — "return the first child that is an
//! element; otherwise null" and friends — not from a snapshot of our output.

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

// ---------------------------------------------------------------------------
// ParentNode: children / childElementCount / lastElementChild (DOM §4.2.6)
// ---------------------------------------------------------------------------

/// `Document` includes `ParentNode`, so `document.children` is the element children of the
/// document — the root element — not `undefined`. Scripts iterate it directly
/// (`[...document.children]`) instead of going through `documentElement`.
#[test]
fn document_children_child_element_count_and_last_element_child() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "[document.children.length,
          document.children[0] === document.documentElement,
          document.children.item(0) === document.documentElement,
          document.childElementCount,
          document.lastElementChild === document.documentElement].join('|')",
        "t",
    );
    assert!(out.is_ok(), "{:?}", out.err());
    assert_eq!(out.unwrap(), "1|true|true|1|true");
}

/// DOM §4.2.6: the collection is "all children that are elements", so text and comment
/// children must not appear in `children`, `childElementCount`, `firstElementChild` or
/// `lastElementChild` (the trailing text node is what breaks a `lastChild` shortcut).
#[test]
fn element_children_ignore_text_and_comment_children() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "var body = document.body;
         var a = document.createElement('a');
         var b = document.createElement('b');
         body.appendChild(document.createTextNode('lead'));
         body.appendChild(a);
         body.appendChild(document.createComment('gap'));
         body.appendChild(b);
         body.appendChild(document.createTextNode('trail'));
         [body.children.length, body.children[0] === a, body.children[1] === b,
          body.childElementCount, body.firstElementChild === a,
          body.lastElementChild === b].join('|')",
        "t",
    );
    assert!(out.is_ok(), "{:?}", out.err());
    assert_eq!(out.unwrap(), "2|true|true|2|true|true");
}

/// A document fragment includes `ParentNode` but has no document around it.
#[test]
fn document_fragment_children_and_last_element_child() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "var fragment = document.createDocumentFragment();
         var span = document.createElement('span');
         fragment.appendChild(span);
         fragment.appendChild(document.createTextNode('tail'));
         [fragment.children.length, fragment.children[0] === span,
          fragment.childElementCount, fragment.lastElementChild === span].join('|')",
        "t",
    );
    assert!(out.is_ok(), "{:?}", out.err());
    assert_eq!(out.unwrap(), "1|true|1|true");
}

// ---------------------------------------------------------------------------
// NonDocumentTypeChildNode: nextElementSibling / previousElementSibling (DOM §4.2.7)
// ---------------------------------------------------------------------------

/// DOM §4.2.7: `nextElementSibling`/`previousElementSibling` are implemented by `Element`
/// *and* `CharacterData`, so the walk starts from a `Text` node as well — the case that
/// breaks a naive `nextSibling` read.
#[test]
fn element_siblings_skip_text_and_comment_nodes() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "var body = document.body;
         var a = document.createElement('a');
         var b = document.createElement('b');
         var t1 = document.createTextNode('t1');
         var t2 = document.createTextNode('t2');
         body.appendChild(a);
         body.appendChild(t1);
         body.appendChild(document.createComment('gap'));
         body.appendChild(t2);
         body.appendChild(b);
         [a.nextElementSibling === b, t1.nextElementSibling === b,
          t2.previousElementSibling === a, a.previousElementSibling === null,
          b.nextElementSibling === null, body.nextElementSibling === null,
          typeof document.nextElementSibling === 'undefined'].join('|')",
        "t",
    );
    assert!(out.is_ok(), "{:?}", out.err());
    assert_eq!(out.unwrap(), "true|true|true|true|true|true|true");
}

// ---------------------------------------------------------------------------
// Node.parentElement (DOM §4.4)
// ---------------------------------------------------------------------------

/// DOM §4.4: `parentElement` is "the parent if it is an element, otherwise null", so the
/// document parent and a detached node both answer `null` while the `Text` child of an
/// element still answers that element.
#[test]
fn parent_element_is_null_when_the_parent_is_not_an_element() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "var body = document.body;
         var a = document.createElement('a');
         body.appendChild(a);
         var text = document.createTextNode('x');
         a.appendChild(text);
         [a.parentElement === body, text.parentElement === a,
          document.documentElement.parentElement === null,
          document.parentElement === null,
          document.createElement('p').parentElement === null,
          document.createDocumentFragment().parentElement === null].join('|')",
        "t",
    );
    assert!(out.is_ok(), "{:?}", out.err());
    assert_eq!(out.unwrap(), "true|true|true|true|true|true");
}

// ---------------------------------------------------------------------------
// Node.isSameNode / Node.getRootNode (DOM §4.4)
// ---------------------------------------------------------------------------

/// DOM §4.4: `isSameNode(other)` is the identity test frameworks use instead of `===` when
/// the argument may come from another realm. The nullable `Node?` type makes `null` false.
#[test]
fn is_same_node_compares_node_identity() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "var body = document.body;
         var clone = body.cloneNode(true);
         [body.isSameNode(body), body.isSameNode(document.body),
          body.isSameNode(document.head), body.isSameNode(null),
          body.isSameNode(clone), document.isSameNode(document)].join('|')",
        "t",
    );
    assert!(out.is_ok(), "{:?}", out.err());
    assert_eq!(out.unwrap(), "true|true|false|false|false|true");
}

/// DOM §4.4 `getRootNode(options)`: `composed` decides whether the walk stops at a shadow
/// root or continues through its host to the document. The default keeps the shadow root;
/// a detached node is its own root.
#[test]
fn get_root_node_honours_the_composed_option() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "var host = document.createElement('div');
         document.body.appendChild(host);
         var root = host.attachShadow({ mode: 'open' });
         var child = document.createElement('span');
         var inner = document.createElement('b');
         root.appendChild(child);
         child.appendChild(inner);
         var detached = document.createElement('p');
         [child.getRootNode() === root,
          child.getRootNode({ composed: false }) === root,
          inner.getRootNode({ composed: true }) === document,
          child.getRootNode({ composed: true }) === document,
          host.getRootNode({ composed: true }) === document,
          detached.getRootNode() === detached,
          document.getRootNode() === document].join('|')",
        "t",
    );
    assert!(out.is_ok(), "{:?}", out.err());
    assert_eq!(out.unwrap(), "true|true|true|true|true|true|true");
}
// ---------------------------------------------------------------------------
// Attr (DOM §4.9)
// ---------------------------------------------------------------------------

/// DOM §4.9: `Attr` is a node (`nodeType` 2) whose `localName` is the attribute's name, and
/// it keeps reporting `value`. Attribute walkers branch on `nodeType === 2` before reading
/// `nodeValue`, so an `undefined` there sends them down the element path.
#[test]
fn attr_exposes_node_type_local_name_and_value() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "var el = document.createElement('div');
         el.setAttribute('data-x', 'one');
         var attr = el.getAttributeNode('data-x');
         var named = el.attributes[0];
         [attr.nodeType, attr.localName, attr.value, attr.name,
          named.nodeType, named.localName].join('|')",
        "t",
    );
    assert!(out.is_ok(), "{:?}", out.err());
    assert_eq!(out.unwrap(), "2|data-x|one|data-x|2|data-x");
}

// ---------------------------------------------------------------------------
// Shape of the mixins (DOM §4.2.6/§4.2.7: who implements what)
// ---------------------------------------------------------------------------

/// `ParentNode` is not implemented by `Text`/`Comment`, and `Document` is not a
/// `NonDocumentTypeChildNode`, so those members must stay absent instead of leaking from the
/// shared node-wrapper table.
#[test]
fn mixin_members_do_not_leak_to_interfaces_that_lack_them() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "var text = document.createTextNode('x');
         [typeof text.children, typeof text.childElementCount,
          typeof text.lastElementChild, text.nextElementSibling === null,
          typeof document.createComment('c').children].join('|')",
        "t",
    );
    assert!(out.is_ok(), "{:?}", out.err());
    assert_eq!(out.unwrap(), "undefined|undefined|undefined|true|undefined");
}
