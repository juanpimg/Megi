//! `IntersectionObserver` behaviour (W3C Intersection Observer §2–§3).
//!
//! Geometry comes from the layout provider, exactly like `getBoundingClientRect`, and
//! the callback is delivered on the deterministic microtask checkpoint where
//! `MutationObserver` records are already delivered. No threads, no wall clock.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use std::collections::HashMap;
use std::sync::Arc;

use megi_core::{Document, NodeId};
use megi_js::JsRuntime;
use megi_js::host::{LayoutProvider, LayoutRect, ViewportInfo};

fn runtime() -> JsRuntime {
    JsRuntime::new().expect("runtime")
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> LayoutRect {
    LayoutRect {
        border_box: (x, y, width, height),
        content_box: (x, y, width, height),
    }
}

fn find_element(doc: &Document, id: &str) -> NodeId {
    let body = doc.body().expect("body");
    doc.descendants(body)
        .find(|node| {
            doc.try_node(*node)
                .and_then(|n| n.as_element())
                .is_some_and(|el| el.get_attribute("id").as_deref() == Some(id))
        })
        .expect("element with id")
}

/// Creates `#a`, `#b`, `#c` in the body and installs the given geometry for them.
fn document_with_boxes(rt: &mut JsRuntime, boxes: &[(&str, LayoutRect)]) {
    rt.eval(
        "document.body.innerHTML = '<div id=\"a\"></div><div id=\"b\"></div><div id=\"c\"></div>'",
        "setup",
    )
    .expect("build DOM");
    let mut rects: HashMap<NodeId, LayoutRect> = HashMap::new();
    {
        let document = rt.document();
        for (id, layout) in boxes {
            rects.insert(find_element(&document, id), *layout);
        }
    }
    let provider: LayoutProvider =
        Arc::new(move |_document: &megi_core::Document, node| rects.get(&node).copied());
    rt.set_layout_provider(provider);
    rt.set_viewport_provider(Arc::new(|| ViewportInfo {
        width: 1000,
        height: 500,
        device_pixel_ratio: 1.0,
        scroll_x: 0.0,
        scroll_y: 0.0,
    }));
}

fn eval(rt: &mut JsRuntime, expression: &str) -> String {
    rt.eval(expression, "assertion").expect("eval")
}

/// §3.2: the first delivery reports every observed target, even without a change.
#[test]
fn intersection_observer_reports_initial_entries_against_the_viewport() {
    let mut rt = runtime();
    document_with_boxes(
        &mut rt,
        &[
            ("a", rect(0.0, 0.0, 100.0, 100.0)),
            ("b", rect(0.0, 450.0, 100.0, 100.0)),
            ("c", rect(0.0, 600.0, 100.0, 100.0)),
        ],
    );
    rt.eval(
        "window.__log = [];
         window.__calls = 0;
         var io = new IntersectionObserver(function (entries) {
           __calls += 1;
           for (var i = 0; i < entries.length; i++) {
             var entry = entries[i];
             __log.push(entry.target.id + ':' + entry.intersectionRatio.toFixed(2) + ':'
               + entry.isIntersecting + ':' + entry.intersectionRect.height
               + ':' + (entry.rootBounds === null ? 'null' : entry.rootBounds.height));
           }
         });
         io.observe(document.getElementById('a'));
         io.observe(document.getElementById('b'));
         io.observe(document.getElementById('c'));
         'ok'",
        "setup",
    )
    .expect("observe");
    rt.run_microtasks().expect("delivery");

    assert_eq!(eval(&mut rt, "__calls"), "1");
    assert_eq!(
        eval(&mut rt, "__log.join('|')"),
        "a:1.00:true:100:500|b:0.50:true:50:500|c:0.00:false:0:500"
    );
}

/// §2.1: `takeRecords()` returns the pending entries and does not call back.
#[test]
fn intersection_observer_take_records_drains_without_calling_back() {
    let mut rt = runtime();
    document_with_boxes(&mut rt, &[("a", rect(0.0, 0.0, 100.0, 100.0))]);
    rt.eval(
        "window.__calls = 0;
         var io = new IntersectionObserver(function () { __calls += 1; });
         io.observe(document.getElementById('a'));
         window.__taken = io.takeRecords().map(function (entry) {
           return entry.target.id + ':' + entry.intersectionRatio.toFixed(2)
             + ':' + entry.boundingClientRect.width;
         }).join('|');
         window.__again = io.takeRecords().length;
         'ok'",
        "setup",
    )
    .expect("takeRecords");
    rt.run_microtasks().expect("delivery");

    assert_eq!(eval(&mut rt, "__taken"), "a:1.00:100");
    assert_eq!(eval(&mut rt, "__again"), "0");
    assert_eq!(
        eval(&mut rt, "__calls"),
        "0",
        "takeRecords() consumes the entries: the callback must not run"
    );
}

/// §2.3: `unobserve` stops tracking one target, `disconnect` stops all of them.
#[test]
fn intersection_observer_unobserve_and_disconnect_stop_delivery() {
    let mut rt = runtime();
    document_with_boxes(
        &mut rt,
        &[
            ("a", rect(0.0, 0.0, 100.0, 100.0)),
            ("b", rect(0.0, 0.0, 50.0, 50.0)),
        ],
    );
    rt.eval(
        "window.__log = [];
         var el = document.getElementById('a');
         var other = document.getElementById('b');
         var io = new IntersectionObserver(function (entries) {
           for (var i = 0; i < entries.length; i++) { __log.push(entries[i].target.id); }
         });
         io.observe(el);
         io.unobserve(el);
         io.observe(other);
         'ok'",
        "setup",
    )
    .expect("observe");
    rt.run_microtasks().expect("delivery");
    assert_eq!(eval(&mut rt, "__log.join(',')"), "b");

    rt.eval(
        "window.__log = []; var disposable = new IntersectionObserver(function (entries) {
           for (var i = 0; i < entries.length; i++) { __log.push(entries[i].target.id); }
         });
         disposable.observe(document.getElementById('b'));
         disposable.disconnect();
         'ok'",
        "setup",
    )
    .expect("disconnect");
    rt.run_microtasks().expect("delivery");
    assert_eq!(
        eval(&mut rt, "__log.join(',')"),
        "",
        "disconnect() must clear every target"
    );
}

/// §2.1: `rootMargin` and `threshold` are parsed, normalised and exposed.
#[test]
fn intersection_observer_parses_options() {
    let mut rt = runtime();
    document_with_boxes(&mut rt, &[("a", rect(0.0, 0.0, 100.0, 100.0))]);
    rt.eval(
        "var io = new IntersectionObserver(function () {}, {
           rootMargin: '10px 5%',
           threshold: [0.5, 0, 1, 0.5]
         });
         window.__thresholds = io.thresholds.join(',');
         window.__margin = io.rootMargin;",
        "setup",
    )
    .expect("options");
    assert_eq!(
        eval(&mut rt, "__thresholds"),
        "0,0.5,1",
        "thresholds are sorted and de-duplicated (§2.1)"
    );
    assert_eq!(
        eval(&mut rt, "__margin"),
        "10px 5% 10px 5%",
        "the getter serializes all four sides (§2.2)"
    );

    let error = rt
        .eval(
            "new IntersectionObserver(function () {}, { threshold: 1.5 })",
            "setup",
        )
        .expect_err("a threshold outside [0, 1] must throw");
    assert!(error.to_string().contains("[0, 1]"), "got {error}");

    let error = rt
        .eval("new IntersectionObserver(42)", "setup")
        .expect_err("a non-callable callback must throw");
    assert!(
        error.to_string().contains("must be a function"),
        "got {error}"
    );
}

/// §2.1/§3.2: an element root clips the target, and the margins inflate the root box.
#[test]
fn intersection_observer_root_element_and_margin_clip_the_target() {
    let mut rt = runtime();
    rt.eval(
        "document.body.innerHTML = '<div id=\"root\" style=\"width:50px;height:50px\"></div><div id=\"target\"></div>'",
        "setup",
    )
    .expect("build DOM");
    let mut rects: HashMap<NodeId, LayoutRect> = HashMap::new();
    {
        let document = rt.document();
        rects.insert(find_element(&document, "root"), rect(0.0, 0.0, 50.0, 50.0));
        rects.insert(
            find_element(&document, "target"),
            rect(0.0, 0.0, 100.0, 100.0),
        );
    }
    let provider: LayoutProvider =
        Arc::new(move |_document: &megi_core::Document, node| rects.get(&node).copied());
    rt.set_layout_provider(provider);
    rt.set_viewport_provider(Arc::new(|| ViewportInfo {
        width: 1000,
        height: 500,
        device_pixel_ratio: 1.0,
        scroll_x: 0.0,
        scroll_y: 0.0,
    }));

    rt.eval(
        "window.__log = [];
         var io = new IntersectionObserver(function (entries) {
           for (var i = 0; i < entries.length; i++) {
             var entry = entries[i];
             __log.push(entry.intersectionRatio.toFixed(2) + ':'
               + entry.intersectionRect.width + ':' + entry.rootBounds.width);
           }
         }, { root: document.getElementById('root') });
         io.observe(document.getElementById('target'));
         'ok'",
        "setup",
    )
    .expect("observe");
    rt.run_microtasks().expect("delivery");
    assert_eq!(
        eval(&mut rt, "__log.join('|')"),
        "0.25:50:50",
        "an element root clips the target to its own box"
    );

    rt.eval(
        "window.__log = [];
         var padded = new IntersectionObserver(function (entries) {
           __log.push(entries[0].rootBounds.width + ':' + entries[0].intersectionRect.width);
         }, { root: document.getElementById('root'), rootMargin: '10px' });
         padded.observe(document.getElementById('target'));
         'ok'",
        "setup",
    )
    .expect("observe");
    rt.run_microtasks().expect("delivery");
    assert_eq!(
        eval(&mut rt, "__log.join('|')"),
        "70:60",
        "rootMargin grows the root box (70 wide) before clipping the 100px target"
    );
}

/// A callback that throws is reported once; the other observers still get their turn.
#[test]
fn intersection_observer_callback_errors_do_not_starve_others() {
    let mut rt = runtime();
    document_with_boxes(
        &mut rt,
        &[
            ("a", rect(0.0, 0.0, 100.0, 100.0)),
            ("b", rect(0.0, 0.0, 50.0, 50.0)),
        ],
    );
    rt.eval(
        "window.__errors = 0;
         window.__reached = 0;
         window.onerror = function () { __errors += 1; };
         var broken = new IntersectionObserver(function () { throw new Error('boom'); });
         broken.observe(document.getElementById('a'));
         var good = new IntersectionObserver(function (entries) {
           __reached += entries.length;
         });
         good.observe(document.getElementById('b'));
         'ok'",
        "setup",
    )
    .expect("observe");
    let _ = rt.run_microtasks();
    assert_eq!(
        eval(&mut rt, "__reached"),
        "1",
        "a throwing callback must not starve the next observer"
    );
    assert_eq!(eval(&mut rt, "__errors"), "1", "the throw is reported");
}
