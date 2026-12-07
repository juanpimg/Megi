#![cfg(feature = "native-js")]
//! DOM surface of the native `DocumentRealm` bridge, driven like testharness.js.
//!
//! Each test runs a small assertion script inside the realm, then syncs the
//! realm document back and checks the mutation is visible in the shell copy
//! (write-back contract of `DocumentRealm::sync_document`).

use megi_js::native::Budget;
use megi_js::native_host::DocumentRealm;

/// Parses `html`, binds a realm to it and evaluates `assertions` in one command.
fn run(html: &str, assertions: &str) -> megi_core::Document {
    let mut document = megi_html::parse_document(html, false);
    let mut realm = DocumentRealm::with_budget(Budget::default());
    assert!(
        realm
            .bind_document_with_url(&document, "https://example.test/page")
            .expect("bind realm"),
        "document element must bind"
    );
    realm.eval(assertions).expect("assertion script");
    realm.sync_document(&mut document);
    document
}

#[test]
fn realm_exposes_the_testharness_dom_surface_and_writes_it_back() {
    let document = run(
        "<html><head><title>T</title></head><body><p id='p'>hi</p></body></html>",
        r##"
        function check(value, what) {
            if (!value) { throw "failed: " + what; }
        }
        var el = document.createElement("div");
        el.id = "added";
        el.className = "marker";
        el.textContent = "hello";
        document.body.appendChild(el);
        check(el.parentNode === document.body, "parentNode");
        check(document.body.childNodes.length > 0, "childNodes");
        check(document.body.children.length > 0, "children");
        check(el.firstChild !== null, "firstChild");
        check(el.firstChild.nodeType === 3, "text nodeType");
        check(document.getElementById("added") === el, "getElementById identity");
        check(document.querySelector("#added") === el, "querySelector");
        check(document.querySelectorAll("div.marker").length === 1, "querySelectorAll");
        check(document.getElementsByTagName("p").length === 1, "getElementsByTagName");
        check(document.getElementsByClassName("marker").length === 1, "getElementsByClassName");
        el.setAttribute("data-x", "1");
        check(el.getAttribute("data-x") === "1", "getAttribute");
        el.removeAttribute("data-x");
        check(el.getAttribute("data-x") === null, "removeAttribute");
        el.style.display = "none";
        check(el.style.display === "none", "style getter");
        check(el.style.cssText === "display: none;", "style cssText");
        el.style.setProperty("color", "red");
        check(el.style.getPropertyValue("color") === "red", "setProperty");
        check(document.documentElement === document.body.parentNode, "documentElement");
        check(document.head !== null, "head");
        check(document.documentElement.nodeType === 1, "nodeType");
        check(document.readyState === "complete", "readyState");
        check(document.currentScript === null, "currentScript");
        check(window.location.href === "https://example.test/page", "location.href");
        window.name = "realm-name";
        check(window.name === "realm-name", "window.name");
        check(window.addEventListener !== undefined, "window.addEventListener");
        var box = document.createElement("div");
        var first = document.createElement("a");
        var second = document.createElement("b");
        box.appendChild(first);
        box.insertBefore(second, first);
        check(box.firstChild === second, "insertBefore");
        check(box.childNodes.length === 2, "childNodes after insert");
        check(box.children.length === 2, "children after insert");
        check(box.removeChild(first) === first, "removeChild");
        check(box.childNodes.length === 1, "childNodes after remove");
        var fired = false;
        window.addEventListener("custom", function () { fired = true; });
        window.dispatchEvent({ type: "custom", bubbles: false, cancelable: false });
        check(fired, "window.addEventListener");
        var span = document.createElement("span");
        span.innerHTML = "<b>bold</b>";
        check(span.innerHTML === "<b>bold</b>", "innerHTML round-trip");
        "OK"
        "##,
    );
    let added = document.get_element_by_id("added").expect("written back");
    assert_eq!(document.text_content(added), "hello");
    let element = document
        .try_node(added)
        .and_then(|node| node.as_element())
        .expect("element");
    assert_eq!(element.get_attribute("class"), Some("marker"));
    assert_eq!(
        element.get_attribute("style"),
        Some("display: none; color: red;")
    );
}

#[test]
fn realm_location_tracks_the_binding_url() {
    let document = megi_html::parse_document("<html><body></body></html>", false);
    let mut realm = DocumentRealm::with_budget(Budget::default());
    realm
        .bind_document_with_url(&document, "http://127.0.0.1:8000/test.html")
        .expect("bind");
    assert_eq!(
        realm.eval("window.location.href").expect("location"),
        "http://127.0.0.1:8000/test.html"
    );
}
