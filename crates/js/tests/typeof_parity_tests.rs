//! ECMA-262 §12.5.6: `typeof` on built-ins, constants and constructor calls.

use megi_js::JsRuntime;

fn eval(source: &str) -> String {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.eval(source, "typeof.js").expect("eval")
}

#[test]
fn built_in_constructors_report_function() {
    for name in ["Object", "Array", "Function", "Date", "RegExp", "Error"] {
        assert_eq!(eval(&format!("typeof {name}")), "function", "{name}");
    }
}

#[test]
fn math_constants_are_numbers() {
    for name in [
        "PI", "E", "LN2", "LN10", "LOG2E", "LOG10E", "SQRT2", "SQRT1_2",
    ] {
        assert_eq!(eval(&format!("typeof Math.{name}")), "number", "{name}");
    }
}

#[test]
fn calling_date_returns_a_string() {
    assert_eq!(eval("typeof Date()"), "string");
    assert_eq!(eval("typeof Date.now()"), "number");
    assert_eq!(eval("typeof NaN"), "number");
    assert_eq!(eval("typeof Infinity"), "number");
}

#[test]
fn unicode_escapes_in_string_literals_are_decoded() {
    assert_eq!(eval("eval('var x = 0; typeof\\u0009x')"), "number");
    assert_eq!(eval("eval('var x = 0; typeof\\u0020x')"), "number");
}

#[test]
fn bigint_literals_and_constructor() {
    assert_eq!(eval("typeof 0n"), "bigint");
    assert_eq!(eval("typeof BigInt(0n)"), "bigint");
    assert_eq!(eval("typeof BigInt(0)"), "bigint");
    assert_eq!(eval("typeof Object(BigInt(0))"), "object");
}

#[test]
fn typeof_member_of_unresolvable_reference_throws() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let error = runtime
        .eval("typeof x.x", "reference.js")
        .expect_err("ReferenceError");
    assert!(error.to_string().contains("x is not defined"), "{error}");
    assert_eq!(eval("typeof x"), "undefined");
}
