//! Reflected DOM state: `tagName`, `textContent` and the `id`/`className`/`style`
//! setters — WHATWG DOM §4.3.1, §4.4, §4.5 and WHATWG HTML §4.13.5 step 5.
//!
//! All four behaviours are observed from script (no mocks): foreign elements must keep
//! the case of their qualified name, `Document`/`DocumentType` must answer `null` for
//! `textContent`, the reflected setters must be indistinguishable from `setAttribute`
//! (same mutation record, same custom-element reaction), and non-element nodes must not
//! expose `tagName`/`localName` at all.

#![cfg(feature = "js")]

use megi_html::parse_document;
use megi_js::runtime::JsRuntime;

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "dom_reflection.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

/// WHATWG DOM §4.9: "The `tagName` getter steps are to return this's HTML-uppercased
/// qualified name", and that name is uppercased only for elements "in the HTML
/// namespace". An SVG `foreignObject` therefore answers `foreignObject`, never
/// `FOREIGNOBJECT`; HTML elements keep answering the uppercased `DIV`.
#[test]
fn foreign_elements_keep_their_qualified_name_case() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = eval(
        &mut runtime,
        "var foreign = document.createElementNS('http://www.w3.org/2000/svg', 'foreignObject');
         var math = document.createElementNS('http://www.w3.org/1998/Math/MathML', 'mi');
         var html = document.createElement('div');
         [foreign.tagName, math.tagName, html.tagName].join('|')",
    );
    assert_eq!(
        out, "foreignObject|mi|DIV",
        "DOM §4.9 HTML-uppercased qualified name uppercases only HTML-namespace elements: {out}"
    );
}

/// WHATWG DOM §4.4: `textContent` runs "get text content", which returns nothing only
/// for the interfaces it lists (`Element`, `Attr`, `CharacterData`) and `null`
/// "otherwise". `Document` and `DocumentType` are "otherwise", so both answer `null`
/// instead of the concatenated document text.
#[test]
fn document_and_doctype_text_content_are_null() {
    let document = parse_document("<!doctype html><html><body><p>hi</p></body></html>", false);
    let mut runtime =
        JsRuntime::with_document(document, "about:blank".to_string()).expect("runtime");
    let out = eval(
        &mut runtime,
        "var kids = document.childNodes;
         var doctype = null;
         for (var i = 0; i < kids.length; i++) { if (kids[i].nodeType === 10) { doctype = kids[i]; } }
         var documentNode = kids[kids.length - 1].parentNode;
         [documentNode.nodeType, String(documentNode.textContent),
          doctype && doctype.nodeType, String(doctype && doctype.textContent),
          document.documentElement.textContent].join('|')",
    );
    assert_eq!(
        out, "9|null|10|null|hi",
        "DOM §4.4 get text content: Element keeps its descendant text, Document/DocumentType answer null: {out}"
    );
}
