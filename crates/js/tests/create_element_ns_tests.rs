//! #1939: `document.createElementNS` for SVG/MathML element creation.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::runtime::JsRuntime;

#[test]
fn create_element_ns_exposes_namespace_local_name_and_prefix() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg'); \
             var circle = document.createElementNS('http://www.w3.org/2000/svg', 'svg:circle'); \
             var div = document.createElementNS(null, 'div'); \
             [svg.namespaceURI, svg.localName, svg.tagName, \
              circle.prefix, circle.localName, \
              String(div.namespaceURI), div.localName].join('|');",
            "ns.js",
        )
        .expect("eval");
    // WHATWG DOM §4.9: `tagName` is the HTML-uppercased qualified name, which uppercases
    // only elements in the HTML namespace — an SVG `<svg>` therefore answers `svg`.
    assert_eq!(
        out,
        "http://www.w3.org/2000/svg|svg|svg|svg|circle|null|div"
    );
}
