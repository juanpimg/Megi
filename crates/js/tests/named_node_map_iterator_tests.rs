//! `NamedNodeMap` iteration — WebIDL §3.7.9, DOM §4.9.
//!
//! github.com bootstraps with `[...document.documentElement.attributes]`
//! (`core-de8e12660f6e97e8.js:138:2597`, inside the `$4` accessor). WebIDL
//! §3.7.9 gives every interface with an indexed property getter a default
//! `%Symbol.iterator%` (defined as `%Array.prototype.values%`), so the spread
//! must walk the indexed snapshot instead of throwing
//! `TypeError: value with type `object` is not iterable`.
//!
//! The map must stay a plain platform object: `Array.isArray` is `false` in
//! browsers, so "return an Array instead" is not an acceptable fix.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::runtime::JsRuntime;

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "named_node_map_iterator.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

#[test]
fn attributes_are_iterable_with_for_of_and_spread() {
    let mut runtime = JsRuntime::new().expect("runtime");
    // DOM §4.9: a NamedNodeMap is ordered by attribute insertion; the attribute
    // objects expose `name`/`value` (WebIDL `Attr`).
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var el = document.createElement('div');
                 el.setAttribute('id', 'a');
                 el.setAttribute('data-x', '1');
                 try {
                     var walked = [];
                     for (const attr of el.attributes) {
                         walked.push(attr.name + '=' + attr.value);
                     }
                     var spread = [...el.attributes];
                     return [walked.join(','), spread.length,
                             Array.isArray(el.attributes),
                             typeof el.attributes[Symbol.iterator],
                             spread[0].name].join('|');
                 } catch (e) {
                     return 'throw:' + e.name + ':' + e.message;
                 }
             })()"
        ),
        "id=a,data-x=1|2|false|function|id"
    );
}

#[test]
fn document_element_attributes_are_iterable() {
    let mut runtime = JsRuntime::new().expect("runtime");
    // The exact shape github.com runs: a spread of the root element's attributes
    // must produce one entry per attribute (an empty map is still iterable).
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 document.documentElement.setAttribute('lang', 'en');
                 try {
                     var names = [...document.documentElement.attributes].map(function (a) {
                         return a.name;
                     });
                     return names.join(',');
                 } catch (e) {
                     return 'throw:' + e.name + ':' + e.message;
                 }
             })()"
        ),
        "lang"
    );
}
