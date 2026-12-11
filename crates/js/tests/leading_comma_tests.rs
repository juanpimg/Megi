//! Boa 0.22 rejects a comma that starts a line inside a declarator list
//! (`const a = 1
//! , b = 2`). ECMA-262 ASI never inserts a semicolon before a comma, so the engine
//! normalizes the source before parsing (lit bundles hit this).

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::runtime::JsRuntime;

#[test]
fn leading_comma_in_declarator_list_is_accepted() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let value = runtime
        .eval(
            "const a = 1\n,b = 2\n,{x: c} = {x: 3};\nString(a + b + c)",
            "leading-comma.js",
        )
        .expect("valid ECMAScript must parse");
    assert_eq!(value, "6");
}

#[test]
fn leading_comma_after_a_line_comment_is_accepted() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let value = runtime
        .eval(
            "const a = 1 // note\n, b = 2;\nString(a + b)",
            "comment-comma.js",
        )
        .expect("comma after a line comment must parse");
    assert_eq!(value, "3");
}

#[test]
fn strings_templates_and_comments_keep_their_content() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let value = runtime
        .eval(
            "var s = 'a\\n,b'; var t = `x\\n,y`; /* c\\n,d */\nString(s + '|' + t)",
            "strings.js",
        )
        .expect("eval");
    assert_eq!(value, "a\n,b|x\n,y");
}
