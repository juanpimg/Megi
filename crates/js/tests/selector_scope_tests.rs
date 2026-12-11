//! `:scope` scoped selector queries and the `SyntaxError` required for invalid selector lists.
//!
//! DataTables 2.x `_fnBrowserDetect`/`_fnBuildHead` run `$('td, th', row)`. jQuery turns that
//! into `row.querySelectorAll(':scope td, :scope th')` (jQuery 3.5.1, "Take advantage of
//! querySelectorAll" block), so an engine that parses `:scope` but never matches it hands
//! jQuery an empty NodeList instead of an error, and the table header detection collapses.
//!
//! Selectors Level 4 §3.5 defines `:scope` as the contextual reference element; DOM Standard
//! §4.2.5/§4.2.6 (`querySelector`, `querySelectorAll`) and §4.2.4 (`matches`) require a
//! `SyntaxError` when the selector list does not parse.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::{Budget, JsRuntime};

fn runtime() -> JsRuntime {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_budget(Budget::default());
    let _ = runtime.eval("document.body.innerHTML='';", "setup.js");
    runtime
}

/// Builds a 1x3 header table and returns the header row as the last expression value.
const BUILD_TABLE: &str = "var table = document.createElement('table'); \
     var thead = document.createElement('thead'); \
     var tr = document.createElement('tr'); \
     var names = ['a', 'b', 'c']; \
     for (var k = 0; k < names.length; k++) { \
         var th = document.createElement('th'); th.textContent = names[k]; tr.appendChild(th); \
     } \
     thead.appendChild(tr); table.appendChild(thead); document.body.appendChild(table);";

#[test]
fn element_query_selector_all_with_scope_prefix_finds_cells() {
    let mut runtime = runtime();
    runtime.eval(BUILD_TABLE, "build.js").expect("build table");
    let out = runtime
        .eval(
            "var tr = document.querySelector('thead tr'); \
             var all = tr.querySelectorAll(':scope th'); \
             var group = tr.querySelectorAll(':scope td, :scope th'); \
             var single = tr.querySelector(':scope > th'); \
             all.length + ':' + group.length + ':' + (single && single.textContent);",
            "scope.js",
        )
        .expect("eval");
    assert_eq!(out, "3:3:a");
}

#[test]
fn scope_matches_the_contextual_reference_element() {
    let mut runtime = runtime();
    runtime.eval(BUILD_TABLE, "build.js").expect("build table");
    let out = runtime
        .eval(
            "var tr = document.querySelector('thead tr'); \
             var self = tr.matches(':scope'); \
             var docScope = document.querySelectorAll(':scope').length; \
             var ownScope = tr.querySelectorAll(':scope').length; \
             var html = document.querySelectorAll(':scope > body').length; \
             self + ':' + docScope + ':' + ownScope + ':' + html;",
            "scope2.js",
        )
        .expect("eval");
    assert_eq!(out, "true:1:0:1");
}

#[test]
fn invalid_selector_list_throws_syntax_error() {
    let mut runtime = runtime();
    let out = runtime
        .eval(
            "var name = 'no-throw'; \
             try { document.querySelectorAll('p:unknown-pseudo'); } \
             catch (e) { name = e.name + ':' + (e instanceof SyntaxError); } \
             var second = 'no-throw'; \
             try { document.body.matches('p:not('); } \
             catch (e) { second = e.name; } \
             name + '/' + second;",
            "syntax-error.js",
        )
        .expect("eval");
    assert_eq!(out, "SyntaxError:true/SyntaxError");
}

/// The DataTables pattern: a grouped selector with an element context. jQuery rewrites it to a
/// `:scope`-prefixed list and reads `this.colSpan` per cell.
#[test]
fn jquery_group_selector_with_element_context_finds_cells() {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            let mut runtime = runtime();
            let source = include_str!("fixtures/jquery-3.5.1.min.js");
            runtime
                .eval(source, "jquery-3.5.1.min.js")
                .expect("jQuery 3.5.1");
            runtime.eval(BUILD_TABLE, "build.js").expect("build table");
            let out = runtime
                .eval(
                    "var row = jQuery('thead tr'); \
                     var count = 0; \
                     jQuery('td, th', row).each(function () { count++; }); \
                     var byElement = 0; \
                     jQuery('td, th', row[0]).each(function () { byElement++; }); \
                     count + ':' + byElement;",
                    "datatables-pattern.js",
                )
                .expect("eval");
            assert_eq!(out, "3:3");
        })
        .unwrap()
        .join()
        .expect("thread");
}
