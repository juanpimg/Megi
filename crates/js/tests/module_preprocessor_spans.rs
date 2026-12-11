//! Module preprocessing of minified bundle shapes (github.com rspack output).
//!
//! The module preprocessor is a text pass over the source: it lifts `import`/`export`
//! declarations into a generated wrapper and evaluates the remainder as a classic script
//! (the documented subset in `JsRuntime::eval_module`). Statement boundaries therefore have
//! to be found by lexing, not by splitting lines: a minified bundle is one enormous line
//! and it contains template literals that span several lines. A literal that is not tracked
//! across the newline leaves the rest of the line "inside a template", so the top-level
//! `import`/`export` declarations that follow it are never lifted and reach the parser as
//! syntax errors (ECMA-262 §16.2.1.5 `import`, §16.2.3 `export`).
//!
//! `import.meta` is a `MetaProperty` (ECMA-262 §13.3.12) whose `url` member the host
//! supplies (WHATWG HTML §8.1.3.1). Only the exact text `import.meta.url` used to be
//! replaced, so `import.meta` on its own — and `import.meta` written with whitespace around
//! the dot, which the grammar allows — was left for the parser and failed.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use std::collections::HashMap;
use std::sync::Arc;

use megi_js::JsError;
use megi_js::runtime::{Budget, JsRuntime};

/// Runtime whose module loader serves the given `(url, source)` pairs; specifiers are
/// resolved as absolute URLs so the fixtures stay short.
fn runtime_with(modules: &[(&str, &str)]) -> JsRuntime {
    let sources: HashMap<String, String> = modules
        .iter()
        .map(|(url, source)| ((*url).to_owned(), (*source).to_owned()))
        .collect();
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_module_resolver(Arc::new(|specifier, _base| Ok(Some(specifier.to_owned()))));
    runtime.set_module_loader(Arc::new(move |url| {
        sources
            .get(url)
            .cloned()
            .ok_or_else(|| JsError::ModuleNotFound(url.to_owned()))
    }));
    runtime
}

fn evaluate(runtime: &mut JsRuntime, source: &str) -> megi_js::ModuleOutcome {
    runtime
        .eval_module(source, "app.js", "mem://app.js", &Budget::default())
        .unwrap_or_else(|error| panic!("module failed: {error}"))
}

fn export<'a>(outcome: &'a megi_js::ModuleOutcome, name: &str) -> &'a str {
    outcome
        .exports
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
        .unwrap_or_else(|| panic!("no export {name}: {:?}", outcome.exports))
}

#[test]
fn import_meta_url_after_a_template_that_spans_lines() {
    let mut runtime = runtime_with(&[]);
    // The template opens on line 1 and closes on line 2; the rest of line 2 belongs to the
    // same (minified) line as the template's closing backtick.
    let outcome = evaluate(
        &mut runtime,
        "const banner = `hero\nband`;export const meta = import.meta.url;",
    );
    assert_eq!(export(&outcome, "meta"), "mem://app.js");
}

#[test]
fn minified_static_import_after_a_template_that_spans_lines() {
    let mut runtime = runtime_with(&[(
        "mem://wp-runtime.js",
        "export function load(){ return 'wp'; }",
    )]);
    // `import{...}from"spec"` with no space is what rspack emits, and it follows a
    // multi-line template on the same line (core-*.js, line 146 of the github bundle).
    let outcome = evaluate(
        &mut runtime,
        "const banner = `hero\nband`;import{load as h}from\"mem://wp-runtime.js\";export const value = h();",
    );
    assert_eq!(export(&outcome, "value"), "wp");
}

#[test]
fn top_level_export_after_a_template_on_a_long_line() {
    let mut runtime = runtime_with(&[]);
    // landing-pages-*.js is one 2.4 MB line; the failure must not depend on line length.
    let filler = "y".repeat(128 * 1024);
    let source = format!("const banner = `hero\nband`;export const value = \"{filler}\";");
    let outcome = evaluate(&mut runtime, &source);
    assert_eq!(export(&outcome, "value").len(), filler.len());
}

#[test]
fn import_meta_is_a_meta_property_with_a_url() {
    let mut runtime = runtime_with(&[]);
    // `import.meta` alone is legal (MetaProperty, ECMA-262 §13.3.12) and `url` is the only
    // property the host must supply (WHATWG HTML §8.1.3.1).
    let outcome = evaluate(
        &mut runtime,
        "export const same = import.meta === import.meta;\n\
         export const url = import.meta.url;\n\
         export const spaced = import . meta . url;",
    );
    assert_eq!(export(&outcome, "same"), "true");
    assert_eq!(export(&outcome, "url"), "mem://app.js");
    assert_eq!(export(&outcome, "spaced"), "mem://app.js");
}

#[test]
fn import_meta_text_inside_a_string_is_not_rewritten() {
    let mut runtime = runtime_with(&[]);
    let outcome = evaluate(
        &mut runtime,
        "export const literal = \"import.meta.url\";\nexport const template = `import.meta.url`;",
    );
    assert_eq!(export(&outcome, "literal"), "import.meta.url");
    assert_eq!(export(&outcome, "template"), "import.meta.url");
}
