//! Unit tests for [`needs_native_module_path`] (module-path heuristic, #2242).
//!
//! Every case states the syntactic construct the scanner has to understand; a test whose
//! source is not valid JS is explicit about it.

use super::needs_native_module_path;

fn assert_native(source: &str) {
    assert!(
        needs_native_module_path(source),
        "expected native module path for: {source}"
    );
}

fn assert_not_native(source: &str) {
    assert!(
        !needs_native_module_path(source),
        "expected host module path for: {source}"
    );
}

// --- top-level await: positives ---------------------------------------------------------

#[test]
fn top_level_await_expression_is_native() {
    assert_native("await foo();");
}

#[test]
fn top_level_await_inside_block_is_native() {
    assert_native("{ await foo(); }");
}

#[test]
fn top_level_await_after_function_declaration_is_native() {
    assert_native("async function f() {}\nawait foo();");
}

#[test]
fn top_level_await_inside_for_await_is_native() {
    assert_native("for await (const item of items) {}");
}

#[test]
fn top_level_await_inside_template_substitution_is_native() {
    assert_native("const label = `${await foo()}`;");
}

#[test]
fn top_level_await_as_object_value_is_native() {
    assert_native("const options = { value: await foo() };");
}

#[test]
fn top_level_await_in_class_heritage_is_native() {
    assert_native("class Widget extends (await base()) {}");
}

#[test]
fn top_level_await_after_semicolon_terminated_concise_arrow_is_native() {
    assert_native("const f = (x) => x;\nawait foo();");
}

// --- top-level await: negatives ---------------------------------------------------------

#[test]
fn await_inside_async_function_body_is_not_native() {
    assert_not_native("async function f() { await foo(); }");
}

#[test]
fn await_inside_nested_function_expression_is_not_native() {
    assert_not_native("const f = function () { await foo(); };");
}

#[test]
fn await_inside_concise_arrow_body_is_not_native() {
    assert_not_native("const f = async (x) => await foo(x);");
}

#[test]
fn await_inside_object_method_is_not_native() {
    assert_not_native("const o = { async m() { await foo(); } };");
}

#[test]
fn await_inside_class_method_is_not_native() {
    assert_not_native("class C { async m() { await foo(); } }");
}

#[test]
fn await_inside_class_static_block_is_not_native() {
    assert_not_native("class C { static { await foo(); } }");
}

#[test]
fn await_inside_string_is_not_native() {
    assert_not_native("const s = \"await foo()\";");
}

#[test]
fn await_inside_single_quoted_string_with_escape_is_not_native() {
    assert_not_native("const s = 'it\\'s await';");
}

#[test]
fn await_inside_line_comment_is_not_native() {
    assert_not_native("// await foo()\nconst x = 1;");
}

#[test]
fn await_inside_block_comment_is_not_native() {
    assert_not_native("/* await foo() */\nconst x = 1;");
}

#[test]
fn await_inside_template_text_is_not_native() {
    assert_not_native("const s = `await foo() ${1} more`;");
}

#[test]
fn await_inside_regex_literal_is_not_native() {
    assert_not_native("const pattern = /await foo\\(/;");
}

#[test]
fn await_as_object_property_key_is_not_native() {
    assert_not_native("const o = { await: 1 };");
}

#[test]
fn await_as_object_method_name_is_not_native() {
    assert_not_native("const o = { await() { return 1; } };");
}

#[test]
fn await_as_member_access_is_not_native() {
    // Invalid JS (await is reserved in modules) but a naive scanner must not flag it.
    assert_not_native("foo.await;");
}

#[test]
fn minified_bundle_shape_that_broke_the_substring_test_is_not_native() {
    // Regression for #2242: the old `contains("await")` sent this bundle down the native
    // path, where it failed with `TypeError: not a callable function`.
    assert_not_native("async function f(){return await 1}window.x=f;");
}

// --- dynamic import: positives ----------------------------------------------------------

#[test]
fn dynamic_import_is_native() {
    assert_native("import(\"./x.js\");");
}

#[test]
fn dynamic_import_inside_function_is_native() {
    assert_native("function load() { return import('./x.js'); }");
}

#[test]
fn dynamic_import_inside_template_substitution_is_native() {
    assert_native("const p = `${import('./x.js')}`;");
}

// --- dynamic import: negatives ----------------------------------------------------------

#[test]
fn import_specifier_in_block_comment_is_not_native() {
    assert_not_native("/* import(\"./x.js\") */\nconst x = 1;");
}

#[test]
fn import_specifier_in_string_is_not_native() {
    assert_not_native("const s = 'import(\"./x.js\")';");
}

#[test]
fn import_meta_is_not_dynamic_import() {
    assert_not_native("console.log(import.meta.url);");
}

#[test]
fn import_as_member_access_is_not_dynamic_import() {
    assert_not_native("loader.import('./x.js');");
}

#[test]
fn import_as_object_method_name_is_not_dynamic_import() {
    assert_not_native("const o = { import() { return 1; } };");
}

#[test]
fn static_import_declaration_is_not_dynamic_import() {
    assert_not_native("import { thing } from './module.js';");
}

// --- lexical ambiguity smoke tests ------------------------------------------------------

#[test]
fn division_after_identifier_is_not_parsed_as_regex() {
    assert_native("const half = total / 2;\nawait foo();");
}

#[test]
fn regex_containing_import_text_is_not_dynamic_import() {
    assert_not_native("const pattern = /import\\(/;\nconst x = 1;");
}

#[test]
fn concatenated_identifiers_do_not_contain_await_keyword() {
    assert_not_native("const value = awaitValue + awaits + notawait;");
}
