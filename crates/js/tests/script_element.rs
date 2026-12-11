#![cfg(all(feature = "js", feature = "boa-tests"))]

//! `HTMLScriptElement` content attributes (WHATWG HTML §4.12.1, Web IDL §2.2 reflection).
//!
//! Script-inserted scripts are configured through these IDL attributes, so a missing setter
//! changes how a bundle loads: `s.type = 'module'` left the element classic, and
//! `s.async = false` is how loaders keep chunk order.

use megi_js::JsRuntime;

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "script_element.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

/// `type` and the other `DOMString` attributes reflect their content attribute.
#[test]
fn string_attributes_reflect() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "var s = document.createElement('script');
             s.type = 'module';
             s.charset = 'utf-8';
             s.crossOrigin = 'anonymous';
             s.integrity = 'sha384-abc';
             [s.getAttribute('type'), s.getAttribute('charset'),
              s.getAttribute('crossorigin'), s.getAttribute('integrity'),
              s.type, s.crossOrigin].join(',')"
        ),
        "module,utf-8,anonymous,sha384-abc,module,anonymous",
        "every DOMString attribute round-trips through the content attribute"
    );
}

/// The reflection is per interface: `<div>` has no `.type`, so a framework that writes
/// `div.type = 'x'` gets a plain expando instead of a content attribute.
#[test]
fn non_script_elements_do_not_expose_the_script_interface() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "var d = document.createElement('div');
             d.type = 'module';
             [String(d.getAttribute('type')), typeof d.defer, typeof d.noModule].join(',')"
        ),
        "null,undefined,undefined",
        "HTMLScriptElement members stay on <script>"
    );
}

/// `async`/`defer`/`noModule` are reflected booleans: `true` writes the empty attribute and
/// `false` removes it (Web IDL §2.2.2), which is what keeps an inserted bundle in order.
#[test]
fn boolean_attributes_toggle_the_content_attribute() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "var s = document.createElement('script');
             s.async = true;
             s.defer = 1;
             var on = [s.hasAttribute('async'), s.hasAttribute('defer'), s.async, s.defer].join(',');
             s.async = false;
             s.defer = 0;
             [on, s.hasAttribute('async'), s.hasAttribute('defer'), s.async].join('|')"
        ),
        "true,true,true,true|false|false|false",
        "a false value removes the attribute"
    );
}

/// `text` is the element's text content: reading joins the children and writing replaces
/// them, so `s.text = 'code'` is the inline counterpart of `s.src = 'file.js'`.
#[test]
fn text_is_the_script_body() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "var s = document.createElement('script');
             s.text = 'globalThis.ran = 1';
             var read = s.text;
             s.text = 'globalThis.ran = 2';
             [read, s.text, s.childNodes.length, s.firstChild.nodeType].join('|')"
        ),
        "globalThis.ran = 1|globalThis.ran = 2|1|3",
        "text replaces the children with exactly one text node"
    );
}
