#![cfg(all(feature = "js", feature = "boa-tests"))]

//! jQuery 3.5.1 compatibility (#1880).

use megi_js::{Budget, JsRuntime};

fn runtime() -> JsRuntime {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_budget(Budget::default());
    let _ = runtime.eval("document.body.innerHTML='';", "setup.js");
    runtime
}

/// jQuery's support-detection calls `createElement('fieldset')` on `document`.
#[test]
fn jquery_style_create_element_fieldset() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "var d=document; var t=d.createElement('fieldset'); typeof t;",
        "jquery.js",
    );
    assert!(
        out.is_ok(),
        "createElement(fieldset) failed: {:?}",
        out.err()
    );
    assert_eq!(out.unwrap(), "object");
}

/// jQuery's support-detection compares `compareDocumentPosition` on a created div.
#[test]
fn jquery_style_compare_document_position() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "var d=document; var a=d.createElement('div'), b=d.createElement('div'); \
         d.body.appendChild(a); d.body.appendChild(b); \
         a.compareDocumentPosition(b).toString();",
        "jquery.js",
    );
    assert!(
        out.is_ok(),
        "compareDocumentPosition failed: {:?}",
        out.err()
    );
}

/// Full jQuery 3.5.1 must initialize without throwing (#1880).
#[test]
fn jquery_351_initializes() {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            let mut runtime = runtime();
            let source = include_str!("fixtures/jquery-3.5.1.min.js");
            let out = runtime.eval(source, "jquery-3.5.1.min.js");
            assert!(out.is_ok(), "jQuery 3.5.1 failed: {:?}", out.err());
            let has_jquery = runtime.eval("typeof jQuery", "check.js").unwrap();
            assert_eq!(has_jquery, "function");
        })
        .unwrap()
        .join()
        .unwrap();
}

/// `notifyWith` must stay callable through jQuery's `Deferred.then` progress path:
/// CentralNotice's banner bundle hit "not a callable function" there on Wikipedia.
#[test]
fn jquery_deferred_progress_then_chain() {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            let mut runtime = runtime();
            let source = include_str!("fixtures/jquery-3.5.1.min.js");
            runtime.eval(source, "jquery-3.5.1.min.js").expect("jquery");
            let base = runtime.advance(std::time::Duration::ZERO).expect("pin");
            runtime
                .eval(
                    "var d = jQuery.Deferred();
                     var seen = 'none';
                     d.then(null, null, function (v) { seen = v; });
                     d.notifyWith(null, ['progress']);",
                    "deferred.js",
                )
                .expect("deferred notify");
            // jQuery defers the progress callback to a timer.
            runtime.run_until(base + 100).expect("timers");
            assert_eq!(runtime.eval("seen", "deferred.js").unwrap(), "progress");
        })
        .unwrap()
        .join()
        .unwrap();
}

/// jQuery's support.sortDetached: compareDocumentPosition with a fieldset argument.
#[test]
fn jquery_sort_detached_pattern() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "var d=document; var el=d.createElement('div'); d.body.appendChild(el); \
         (el.compareDocumentPosition(d.createElement('fieldset')) & 1).toString();",
        "jquery.js",
    );
    assert!(out.is_ok(), "sortDetached pattern failed: {:?}", out.err());
}

/// jQuery captures `slice.call(document.childNodes)` during Sizzle init (#1880).
#[test]
fn document_child_nodes_is_array_like() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "var cn = document.childNodes; [typeof cn, cn && cn.length, \
         Array.prototype.slice.call(cn).length].join('|');",
        "jquery.js",
    );
    assert!(out.is_ok(), "childNodes access failed: {:?}", out.err());
    assert_eq!(out.unwrap(), "object|1|1");
}

/// jQuery's UMD wrapper reads `window.document` (not the bare `document` global).
#[test]
fn window_document_is_the_document() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "[typeof window.document, window.document === document].join('|')",
        "t",
    );
    assert!(out.is_ok(), "{:?}", out.err());
    assert_eq!(out.unwrap(), "object|true");
}

/// jQuery's setDocument requires `document.nodeType === 9` and a documentElement.
#[test]
fn document_node_type_and_document_element() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "[document.nodeType, document.documentElement && document.documentElement.tagName].join('|')",
        "t",
    );
    assert!(out.is_ok(), "{:?}", out.err());
    assert_eq!(out.unwrap(), "9|HTML");
}

/// jQuery's support detection calls document.implementation.createHTMLDocument().
#[test]
fn document_implementation_exists() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "[typeof document.implementation, document.implementation && typeof document.implementation.createHTMLDocument].join('|')",
        "t",
    );
    assert!(out.is_ok(), "{:?}", out.err());
    assert_eq!(out.unwrap(), "object|function");
}

/// Modernizr 3.6 calls `document.implementation.hasFeature(feature, version)`
/// unconditionally; DOM §4.5.1 keeps the method and every browser answers
/// `true`, so a missing method aborts the whole bundle.
#[test]
fn document_implementation_reports_every_feature_as_supported() {
    let mut runtime = runtime();
    let out = runtime.eval(
        "[typeof document.implementation.hasFeature, document.implementation.hasFeature('http://www.w3.org/TR/SVG11/feature#Image', '1.1'), document.implementation.hasFeature('', '')].join('|')",
        "t",
    );
    assert!(out.is_ok(), "{:?}", out.err());
    assert_eq!(out.unwrap(), "function|true|true");
}
