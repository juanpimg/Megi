//! WHATWG HTML §3.1.7 "DOM tree accessors": `document.getElementsByName(elementName)`
//! returns a `NodeList` of the HTML elements in the document whose `name` attribute is
//! identical to `elementName`, in tree order.
//!
//! GitHub's `core-*.js` resolves the location hash through it. The `r` frame at
//! `core-de8e12660f6e97e8.js:136:3564` is:
//!
//! ```js
//! function r(e,t){return""===t?null:e.getElementById(t)||e.getElementsByName(t)[0]}
//! ```
//!
//! `getElementById` misses for any `#<fragment>` that is not an id, so every
//! `https://github.com/#…` load evaluates the `||` branch; with the method absent Boa
//! raises `TypeError: not a callable function` and the caller's promise rejects.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_core::{Attribute, Document, Namespace};

use megi_js::runtime::JsRuntime;

/// `html/body` plus the named controls the assertions look at:
/// two `<input name="q">` (tree order), one `<input name="solo">`, one `<input name="Q">`
/// (only a case-sensitive match may see it) and one SVG element carrying `name="q"`
/// (the HTML §3.1.7 algorithm only collects HTML elements).
fn runtime_with_named_controls() -> JsRuntime {
    let mut document = Document::new();
    let html = document.create_element(Namespace::Html, "html", vec![]);
    let body = document.create_element(Namespace::Html, "body", vec![]);
    let first = document.create_element(
        Namespace::Html,
        "input",
        vec![Attribute::new("name", "q"), Attribute::new("value", "one")],
    );
    let second = document.create_element(
        Namespace::Html,
        "input",
        vec![Attribute::new("name", "q"), Attribute::new("value", "two")],
    );
    let solo = document.create_element(
        Namespace::Html,
        "input",
        vec![Attribute::new("name", "solo")],
    );
    let upper =
        document.create_element(Namespace::Html, "input", vec![Attribute::new("name", "Q")]);
    let foreign = document.create_element(
        Namespace::Svg,
        "linearGradient",
        vec![Attribute::new("name", "q")],
    );
    document.append_child(document.root(), html);
    document.append_child(html, body);
    for node in [first, second, solo, upper, foreign] {
        document.append_child(body, node);
    }
    JsRuntime::with_document(document, "https://github.com/#readme".to_string()).expect("runtime")
}

fn observe(script: &str) -> String {
    let mut runtime = runtime_with_named_controls();
    runtime
        .eval(script, "get-elements-by-name.js")
        .unwrap_or_else(|error| panic!("document.getElementsByName threw: {error}"))
}

#[test]
fn get_elements_by_name_collects_html_elements_in_tree_order() {
    let observed = observe(
        r#"(function () {
            const byName = document.getElementsByName("q");
            return [
                typeof document.getElementsByName,
                byName.length,
                byName[0].value,
                byName[1].value,
                byName.item(1).value
            ].join("|");
        })()"#,
    );
    assert_eq!(observed, "function|2|one|two|two");
}

#[test]
fn get_elements_by_name_matches_the_attribute_exactly() {
    let observed = observe(
        r#"(function () {
            return [
                document.getElementsByName("Q").length,
                document.getElementsByName("solo").length,
                document.getElementsByName("q ").length,
                document.getElementsByName("").length,
                document.getElementsByName("missing").length
            ].join("|");
        })()"#,
    );
    // "q" is case-sensitive (§3.1.7 compares the attribute value verbatim), the SVG
    // element named "q" is excluded because only HTML elements participate, and an empty
    // argument matches the elements whose `name` attribute is the empty string: none here.
    assert_eq!(observed, "1|1|0|0|0");
}

#[test]
fn get_elements_by_name_supports_the_hash_fragment_lookup_from_core_js() {
    // The exact shape of `r` in `core-de8e12660f6e97e8.js:136:3564`: the id lookup wins,
    // the name lookup is the fallback, and a `#fragment` naming nothing falls through both
    // lookups to `undefined` (`null || undefined`), which is what GitHub's callers test for.
    let observed = observe(
        r#"(function () {
            function r(e, t) {
                return "" === t ? null : e.getElementById(t) || e.getElementsByName(t)[0];
            }
            const hit = r(document, "q");
            const miss = r(document, "no-such-fragment");
            const empty = r(document, "");
            return [
                hit === null ? "null" : hit.value,
                miss === undefined ? "undefined" : "node",
                empty === null ? "null" : "node"
            ].join("|");
        })()"#,
    );
    assert_eq!(observed, "one|undefined|null");
}
