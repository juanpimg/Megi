#![cfg(all(feature = "js", feature = "boa-tests"))]

//! A document handed to a realm always has its root element.
//!
//! WHATWG HTML §13.2.3 and DOM §4.4: a browser document is never rootless —
//! `about:blank` and every script-created document already carry `<html>`,
//! `<head>` and `<body>`. Megi used to answer `null` from `document.documentElement`
//! for a realm whose document had not been filled yet, which turned a library
//! feature probe into `TypeError: right-hand side of 'in' should be an object`
//! and aborted whole bundles (Wikipedia's ReferenceTooltips gadget).

use megi_core::Document;
use megi_js::JsRuntime;

fn empty_runtime() -> JsRuntime {
    JsRuntime::with_document(Document::new(), "https://example.com/page".to_owned())
        .expect("runtime")
}

#[test]
fn an_empty_document_materialises_the_html_skeleton() {
    let mut runtime = empty_runtime();
    let result = runtime
        .eval(
            "document.documentElement.tagName + '|' + document.head.tagName + '|' \
             + document.body.tagName + '|' + ('ontouchstart' in document.documentElement)",
            "probe",
        )
        .expect("probe evaluates");
    assert_eq!(result, "HTML|HEAD|BODY|false");
}

#[test]
fn a_parsed_document_keeps_its_single_root() {
    let document = megi_html::parse_document("<html><head></head><body>x</body></html>", false);
    let mut runtime =
        JsRuntime::with_document(document, "https://example.com/page".to_owned()).expect("runtime");
    let result = runtime
        .eval(
            "document.documentElement.tagName + '|' + document.querySelectorAll('body').length",
            "probe",
        )
        .expect("probe evaluates");
    assert_eq!(result, "HTML|1");
}
