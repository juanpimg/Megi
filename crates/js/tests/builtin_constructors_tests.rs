#![cfg(feature = "native-vm")]
//! ECMA-262 §19–§22: built-in constructors are callable and constructible.

use megi_js::JsRuntime;

fn eval(source: &str) -> String {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.eval(source, "constructors.js").expect("eval")
}

#[test]
fn built_in_constructors_are_constructible() {
    for (source, expected) in [
        ("typeof new Object()", "object"),
        ("typeof new Array()", "object"),
        ("typeof new Function()", "function"),
        ("typeof new String('x')", "object"),
        ("typeof new Number(1)", "object"),
    ] {
        assert_eq!(eval(source), expected, "{source}");
    }
}

#[test]
fn built_in_constructors_are_callable() {
    assert_eq!(eval("typeof Object()"), "object");
    assert_eq!(eval("typeof Function()"), "function");
    assert_eq!(eval("typeof Reflect"), "object");
}
