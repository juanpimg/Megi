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
}
