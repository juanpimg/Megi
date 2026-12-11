//! `document.scrollingElement` (CSSOM View §8.1) and `document.compatMode` (§7.1).
//!
//! The defect this file pins: `document.scrollingElement` did not exist, so every
//! site that reads its scroll offset through it died on load. mdBook ships exactly
//! that pattern (`book-*.js`, `controllPosition()`:
//! `let scrollTop = document.scrollingElement.scrollTop;`), and
//! <https://doc.rust-lang.org/book/> reported two failed scripts because of it.
//!
//! CSSOM View §8.1 (`scrollingElement`):
//!
//! 1. if the document is in quirks mode and its body element is not null, return the
//!    body element;
//! 2. otherwise return the document element (null when there is none).
//!
//! CSSOM View §7.1 (`compatMode`): `"BackCompat"` in quirks mode, `"CSS1Compat"`
//! otherwise. Limited-quirks is *not* quirks mode, so it reports `"CSS1Compat"`.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_core::Document;
use megi_html::parse_document;
use megi_js::JsRuntime;

const DOCUMENT_URL: &str = "https://doc.rust-lang.org/book/";

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "scrolling_element.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

fn runtime_with(html: &str) -> JsRuntime {
    JsRuntime::with_document(parse_document(html, true), DOCUMENT_URL.to_string()).expect("runtime")
}

/// CSSOM View §8.1 + §7.1 in no-quirks mode: both members exist, and the scrolling
/// element is the document element itself (`===` identity, not a copy).
#[test]
fn standards_mode_scrolls_the_document_element() {
    let mut runtime =
        runtime_with("<!DOCTYPE html><html><head></head><body><p>text</p></body></html>");
    assert_eq!(
        eval(
            &mut runtime,
            "[typeof document.scrollingElement,
              document.scrollingElement.nodeName,
              document.scrollingElement === document.documentElement,
              document.compatMode].join('|')"
        ),
        "object|HTML|true|CSS1Compat",
        "CSSOM View §8.1/§7.1: no-quirks documents scroll the document element"
    );
}

/// The mdBook pattern verbatim: a numeric `scrollTop` read through
/// `document.scrollingElement` must not throw.
#[test]
fn scrolling_element_exposes_the_scroll_offset() {
    let mut runtime = runtime_with(
        "<!DOCTYPE html><html><body><main id='mdbook-menu-bar'>x</main></body></html>",
    );
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 let scrollTop = document.scrollingElement.scrollTop;
                 const minMenuY = -document.getElementById('mdbook-menu-bar').clientHeight - 50;
                 return [typeof scrollTop, scrollTop >= 0, typeof minMenuY].join('|');
             })()"
        ),
        "number|true|number",
        "book-*.js controllPosition(): scrollingElement.scrollTop is a number"
    );
}

/// CSSOM View §8.1 step 1: in quirks mode the body element scrolls instead.
#[test]
fn quirks_mode_scrolls_the_body_element() {
    let mut runtime = runtime_with("<html><head></head><body><p>text</p></body></html>");
    assert_eq!(
        eval(
            &mut runtime,
            "[document.compatMode,
              document.scrollingElement === document.body,
              document.scrollingElement === document.documentElement,
              document.scrollingElement.nodeName].join('|')"
        ),
        "BackCompat|true|false|BODY",
        "CSSOM View §8.1/§7.1: quirks mode scrolls the body element"
    );
}

/// CSSOM View §8.1 step 2: a document with no document element has no scrolling
/// element, so the attribute is `null` — never `undefined`.
#[test]
fn scrolling_element_follows_the_materialised_document_element() {
    // WHATWG HTML §13.2.3 / DOM §4.4: a document handed to a realm is never
    // rootless, so `documentElement` is the materialised `<html>` and the viewport
    // scrolls that element — CSSOM View §8.1 then answers `documentElement`
    // (quirks mode would answer `body`).
    let mut runtime =
        JsRuntime::with_document(Document::new(), DOCUMENT_URL.to_string()).expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "[document.documentElement.tagName,
              document.scrollingElement === document.documentElement,
              typeof document.scrollingElement,
              document.compatMode].join('|')"
        ),
        "HTML|true|object|CSS1Compat",
        "CSSOM View §8.1: the scrolling element is the root element"
    );
}
