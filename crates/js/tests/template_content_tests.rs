//! `HTMLTemplateElement.content` — WHATWG HTML §4.11.3.
//!
//! The flat node wrapper table installs every accessor on every node wrapper and the
//! wrapper deletes the entries its node kind must not expose
//! (`crates/js/src/runtime/node_wrappers.rs`). `content` was missing from that pruning,
//! so every element inherited a getter-only `content`: only `<template>` has the
//! readonly `DocumentFragment` in a browser, and writing `content` on any other element
//! is an ordinary expando there. The getter-only accessor turned it into
//! `TypeError: cannot set non-writable property: content`, which is how GitHub's
//! landing page died (`react-core` writes `n.content = e` on a non-template element)
//! and how its React error boundary replaced the prerendered hero with
//! "Looks like something went wrong!".

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::runtime::JsRuntime;

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "template_content.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

#[test]
fn template_exposes_a_readonly_content_fragment() {
    let mut runtime = JsRuntime::new().expect("runtime");
    // HTML §4.11.3: `template.content` is the template contents DocumentFragment.
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var template = document.createElement('template');
                 return [template.content.nodeName, template.nodeName].join('|');
             })()"
        ),
        "#document-fragment|TEMPLATE"
    );
}

#[test]
fn non_template_elements_accept_content_as_an_expando() {
    let mut runtime = JsRuntime::new().expect("runtime");
    // HTML §4.11.3 gives only `HTMLTemplateElement` a `content`; for every other
    // element the write must succeed and be readable back instead of throwing
    // "cannot set non-writable property: content".
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var meta = document.createElement('meta');
                 meta.setAttribute('name', 'description');
                 meta.content = 'summary';
                 var div = document.createElement('div');
                 div.content = 'x';
                 return [meta.content, div.content].join('|');
             })()"
        ),
        "summary|x"
    );
}
