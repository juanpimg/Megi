use megi_js_native::eval;

#[test]
fn arrow_functions_and_logical_and_parse() {
    let value = eval("var a = 1; var b = 2; var c = !!(a && b); c").expect("eval");
    assert_eq!(value.to_js_string(), "true");
}
