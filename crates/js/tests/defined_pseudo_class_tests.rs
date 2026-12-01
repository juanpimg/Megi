//! `:defined` from the JS side (Selectors Level 4 §5.4, WHATWG HTML §4.13.5).
//!
//! The regression this pins down: https://github.com runs
//! `document.querySelectorAll(':not(:defined),react-partial,.js-sub-dependencies')` and the
//! engine answered with `SyntaxError: ':not(:defined),react-partial,.js-sub-dependencies' is
//! not a valid selector.` three times, because one unknown pseudo-class invalidates the whole
//! selector list. The same query also has to *change its answer* once
//! `customElements.define()` gives the name a definition.

#![cfg(feature = "js")]

use megi_js::runtime::JsRuntime;

#[test]
fn github_selector_list_is_valid_before_and_after_a_definition() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var w = document.createElement('my-widget'); \
             document.body.appendChild(w); \
             var list = ':not(:defined),react-partial,.js-sub-dependencies'; \
             var beforeDefined = w.matches(':defined'); \
             var beforeList = document.querySelectorAll(list).length; \
             customElements.define('my-widget', class extends HTMLElement {}); \
             var afterDefined = w.matches(':defined'); \
             var afterList = document.querySelectorAll(':not(:defined)').length; \
             String(beforeDefined) + '|' + String(beforeList) + '|' + \
             String(afterDefined) + '|' + String(afterList);",
            "t",
        )
        .expect("the GitHub selector list must stay valid");
    assert_eq!(
        out, "false|1|true|0",
        "undefined before the definition (1 match in the list), defined after it: {out}"
    );
}

#[test]
fn builtin_elements_are_defined_from_script() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var div = document.createElement('div'); \
             document.body.appendChild(div); \
             String(div.matches(':defined')) + '|' + \
             String(div.matches(':not(:defined)'));",
            "t",
        )
        .expect("`:defined` on a built-in element");
    assert_eq!(
        out, "true|false",
        "built-in elements are always defined: {out}"
    );
}

#[test]
fn a_definition_is_reported_by_the_document_it_runs_on() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "customElements.define('my-widget', class extends HTMLElement {}); \
             var other = document.createElement('other-widget'); \
             document.body.appendChild(other); \
             String(other.matches(':defined'));",
            "t",
        )
        .expect("definitions are per name");
    assert_eq!(out, "false", "only the defined name becomes defined: {out}");
}
