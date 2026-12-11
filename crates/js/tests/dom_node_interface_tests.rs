//! `Node.nodeName` and `Node.contains` — WHATWG DOM §4.4.
//!
//! Both are load-bearing for real sites: arrive.js (bundled by Primer) resolves changed
//! elements with `node.nodeName.toUpperCase()` and filters them with
//! `rootNode.contains(node)`. With either missing the mutation callback throws
//! `TypeError: not a callable function` / `TypeError: cannot convert 'null' or 'undefined'
//! to object` and the framework never mounts.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::runtime::JsRuntime;

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "dom_node_interface.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

#[test]
fn node_name_reports_the_interface_name() {
    let mut runtime = JsRuntime::new().expect("runtime");
    // DOM §4.4: Element → HTML-uppercased qualified name, Text → #text,
    // DocumentFragment → #document-fragment, Document → #document.
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var el = document.createElement('div');
                 var text = document.createTextNode('x');
                 var fragment = document.createDocumentFragment();
                 return [document.nodeName, document.documentElement.nodeName, el.nodeName,
                         text.nodeName, fragment.nodeName].join('|');
             })()"
        ),
        "#document|HTML|DIV|#text|#document-fragment"
    );
}

#[test]
fn contains_answers_inclusive_descendants() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var parent = document.createElement('div');
                 var child = document.createElement('span');
                 var grand = document.createElement('b');
                 var other = document.createElement('p');
                 parent.appendChild(child);
                 child.appendChild(grand);
                 return [parent.contains(parent), parent.contains(child),
                         parent.contains(grand), parent.contains(other),
                         child.contains(parent)].join(',');
             })()"
        ),
        "true,true,true,false,false"
    );
}

/// WHATWG HTML §3.2.6: every HTML element has an interface object, and `createElement`
/// must produce an instance of it. Sites probe them directly in `instanceof` checks
/// (`e instanceof HTMLMetaElement` in github's mutation observer), so a missing global
/// throws `ReferenceError` inside a callback and aborts the surrounding framework work.
#[test]
fn elements_are_instances_of_their_html_interface() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(eval(&mut runtime, "typeof HTMLMetaElement"), "function");
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var meta = document.createElement('meta');
                 var div = document.createElement('div');
                 var anchor = document.createElement('a');
                 var paragraph = document.createElement('p');
                 return [meta instanceof HTMLMetaElement, div instanceof HTMLDivElement,
                         anchor instanceof HTMLAnchorElement,
                         paragraph instanceof HTMLParagraphElement,
                         div instanceof HTMLElement, div instanceof Element].join(',');
             })()"
        ),
        "true,true,true,true,true,true"
    );
}

/// WHATWG HTML §3.2.6: `<link>` is `HTMLLinkElement`, and the interface must keep the
/// inherited `Element`/`Node` surface so libraries can treat it like any other element.
#[test]
fn link_elements_keep_the_element_prototype_chain() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var link = document.createElement('link');
                 return [typeof HTMLLinkElement, link instanceof HTMLLinkElement,
                         link instanceof HTMLElement, link instanceof Element,
                         link.nodeName].join(',');
             })()"
        ),
        "function,true,true,true,LINK"
    );
}
