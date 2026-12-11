#![cfg(feature = "native-vm")]
//! ECMA-262 §20.4/§28.1: Symbol and Proxy namespaces in the native VM.

use megi_js::JsRuntime;

fn eval(source: &str) -> String {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.eval(source, "symbol-proxy.js").expect("eval")
}

#[test]
fn symbol_namespace_and_values() {
    assert_eq!(eval("typeof Symbol"), "function");
    assert_eq!(eval("typeof Symbol()"), "symbol");
    assert_eq!(eval("typeof Symbol.iterator"), "symbol");
    assert_eq!(eval("typeof Object(Symbol())"), "object");
}

#[test]
fn proxy_preserves_target_type() {
    assert_eq!(eval("typeof new Proxy({}, {})"), "object");
    assert_eq!(eval("typeof new Proxy(function() {}, {})"), "function");
    assert_eq!(eval("typeof Proxy.revocable({}, {}).proxy"), "object");
}
