#![cfg(feature = "native-vm")]
//! ECMAScript §21.3: the Math object is a first-class namespace in the native VM.

use megi_js::JsRuntime;

fn eval(source: &str) -> String {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.eval(source, "math.js").expect("eval")
}

#[test]
fn math_exposes_the_standard_transcendental_functions() {
    for name in [
        "exp", "log", "log2", "log10", "cbrt", "sin", "cos", "tan", "asin", "acos", "atan",
        "atan2", "hypot", "fround", "imul", "clz32",
    ] {
        assert_eq!(eval(&format!("typeof Math.{name}")), "function", "{name}");
    }
}

#[test]
fn math_exp_and_log_match_ecma_semantics() {
    assert_eq!(eval("Math.exp(0)"), "1");
    assert_eq!(eval("Math.log(1)"), "0");
    assert_eq!(eval("Math.log(0)"), "-Infinity");
    assert_eq!(eval("Math.log10(1000)"), "3");
    assert_eq!(eval("Math.cbrt(27)"), "3");
}
