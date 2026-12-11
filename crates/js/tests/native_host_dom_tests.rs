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
    assert_eq!(element.get_attribute("class"), Some("marker".to_owned()));
    assert_eq!(
        element.get_attribute("style"),
        Some("display: none; color: red;".to_owned())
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

#[test]
fn realm_runs_timers_in_due_order_and_honours_clear() {
    // WHATWG HTML §8.1.7: timers run as tasks in due order on the realm's
    // virtual clock; `clearTimeout`/`clearInterval` cancel before they fire.
    let document = megi_html::parse_document("<html><body></body></html>", false);
    let mut realm = DocumentRealm::with_budget(Budget::default());
    realm.bind_document(&document).expect("bind");
    realm
        .eval(
            r#"
            var log = [];
            var cancelled = setTimeout(function () { log.push("cancelled"); }, 0);
            clearTimeout(cancelled);
            setTimeout(function () { log.push("late"); }, 20);
            setTimeout(function () { log.push("early"); }, 0);
            var ticks = 0;
            var interval = setInterval(function () {
                ticks++;
                if (ticks === 2) { clearInterval(interval); }
                log.push("tick" + ticks);
            }, 5);
            window.__timerLog = log;
            "#,
        )
        .expect("timers");
    // Timers run after the script returns, so read the log in the next command.
    let log = realm
        .eval("window.__timerLog.join(',')")
        .expect("timer log");
    assert_eq!(log, "early,tick1,tick2,late");
}

#[test]
fn realm_dispatches_events_through_the_parent_chain() {
    // WHATWG DOM §2.9: listeners run at the target and then bubble through
    // ancestors; `currentTarget` is the node whose listener is running.
    let document = megi_html::parse_document("<html><body></body></html>", false);
    let mut realm = DocumentRealm::with_budget(Budget::default());
    realm.bind_document(&document).expect("bind");
    let log = realm
        .eval(
            r#"
            var log = [];
            var el = document.createElement("div");
            document.body.appendChild(el);
            el.addEventListener("ping", function (event) {
                log.push("el:" + (event.currentTarget === el));
            });
            document.addEventListener("ping", function (event) {
                log.push("doc:" + (event.currentTarget === document));
            });
            el.dispatchEvent({ type: "ping", bubbles: true, cancelable: false });
            log.join(",")
            "#,
        )
        .expect("events");
    assert_eq!(log, "el:true,doc:true");
}
