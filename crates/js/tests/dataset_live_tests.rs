#![cfg(all(feature = "js", feature = "boa-tests"))]

//! `element.dataset` as a live `DOMStringMap` (WHATWG HTML §3.2.6.6).
//!
//! The old implementation built a fresh object from the `data-*` attributes on every read,
//! so `el.dataset.x = "1"` wrote to a throwaway object and left the document untouched.
//! Frameworks that keep state in `data-*` attributes (`el.dataset.state = "ready"`,
//! `delete el.dataset.pending`) therefore silently no-oped, and the mapping back from the
//! camelCase key to the attribute name did not get exercised at all.
//!
//! The assertions below come from the spec's algorithms for supported property names, the
//! getter, the setter and the deleter — including the two cases the spec deliberately makes
//! no-ops: a name that would not round-trip (`data-` prefix) and a dash followed by a
//! lowercase letter.

use megi_js::{Budget, JsRuntime};

fn runtime() -> JsRuntime {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_budget(Budget::SMALL);
    runtime
}

fn eval(runtime: &mut JsRuntime, script: &str) -> String {
    let out = runtime.eval(script, "t");
    assert!(out.is_ok(), "{:?}", out.err());
    out.unwrap()
}

#[test]
fn writes_through_the_map_reach_the_attribute() {
    let mut runtime = runtime();
    let out = eval(
        &mut runtime,
        "var el = document.createElement('div');
         el.dataset.firstName = 'Ada';
         [el.getAttribute('data-first-name'),
          el.hasAttribute('data-first-name'),
          el.dataset.firstName].join('|')",
    );
    assert_eq!(out, "Ada|true|Ada");
}

#[test]
fn reads_see_attributes_written_elsewhere() {
    let mut runtime = runtime();
    let out = eval(
        &mut runtime,
        "var el = document.createElement('div');
         el.setAttribute('data-state', 'ready');
         var first = el.dataset.state;
         el.setAttribute('data-state', 'done');
         [first, el.dataset.state].join('|')",
    );
    assert_eq!(out, "ready|done", "the map must not be a snapshot");
}

#[test]
fn deleting_a_key_removes_the_attribute() {
    let mut runtime = runtime();
    let out = eval(
        &mut runtime,
        "var el = document.createElement('div');
         el.dataset.temp = '1';
         var had = 'temp' in el.dataset;
         delete el.dataset.temp;
         [had, el.hasAttribute('data-temp'), 'temp' in el.dataset].join('|')",
    );
    assert_eq!(out, "true|false|false");
}

#[test]
fn supported_property_names_are_the_camel_cased_attributes() {
    let mut runtime = runtime();
    let out = eval(
        &mut runtime,
        "var el = document.createElement('div');
         el.setAttribute('data-one', '1');
         el.setAttribute('data-two-three', '2');
         el.setAttribute('title', 'x');
         Object.keys(el.dataset).sort().join('|')",
    );
    assert_eq!(out, "one|twoThree");
}

#[test]
fn names_that_cannot_round_trip_are_ignored() {
    let mut runtime = runtime();
    let out = eval(
        &mut runtime,
        "var el = document.createElement('div');
         el.dataset['data-x'] = '1';
         el.dataset['has-dash'] = '2';
         el.dataset.plain = '3';
         [el.hasAttribute('data-data-x'), el.hasAttribute('data-has-dash'),
          el.getAttribute('data-plain'), String(el.dataset['has-dash'])].join('|')",
    );
    assert_eq!(out, "false|false|3|undefined");
}

#[test]
fn the_map_is_an_object_but_not_an_array() {
    let mut runtime = runtime();
    let out = eval(
        &mut runtime,
        "var el = document.createElement('div');
         el.dataset.a = '1';
         [typeof el.dataset, Array.isArray(el.dataset),
          Object.prototype.toString.call(el.dataset)].join('|')",
    );
    assert_eq!(out, "object|false|[object Object]");
}
