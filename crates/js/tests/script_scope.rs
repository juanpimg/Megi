#![cfg(all(feature = "js", feature = "boa-tests"))]

//! Script-scope visibility: `class`/`let`/`const` bindings declared by one classic
//! script must be readable by code compiled earlier (ECMA-262 §9.1.1.4, §16.1.7,
//! WHATWG HTML §8.1.3.1). Real bundles rely on it: a jQuery `ready` callback created
//! by one file constructs a class declared by a later one.
use megi_js::JsRuntime;

fn eval(runtime: &mut JsRuntime, script: &str) -> String {
    runtime
        .eval(script, "scope.js")
        .unwrap_or_else(|error| format!("ERR {error:?}"))
}

#[test]
fn earlier_callback_reads_a_class_declared_by_a_later_script() {
    let mut runtime = JsRuntime::new().expect("runtime");
    eval(
        &mut runtime,
        "window.probe = function(){ return typeof Big; }",
    );
    eval(
        &mut runtime,
        "class Big { constructor(){ this.kind = 'cart'; } }",
    );
    assert_eq!(eval(&mut runtime, "probe()"), "function");
}

#[test]
fn earlier_callback_reads_let_const_and_function_declarations() {
    let mut runtime = JsRuntime::new().expect("runtime");
    eval(
        &mut runtime,
        "window.probe = function(){ return [typeof Counter, typeof LIMIT, typeof boot].join('|'); }",
    );
    eval(
        &mut runtime,
        "class Counter{}\nconst LIMIT = 10;\nlet boot = 1;\nfunction boot2(){}",
    );
    assert_eq!(eval(&mut runtime, "probe()"), "function|number|number");
}

#[test]
fn the_mirrored_property_reads_the_live_binding() {
    let mut runtime = JsRuntime::new().expect("runtime");
    eval(&mut runtime, "let shared = 1;");
    assert_eq!(eval(&mut runtime, "window.shared"), "1");
    eval(&mut runtime, "shared = 2;");
    assert_eq!(eval(&mut runtime, "window.shared"), "2");
}

#[test]
fn a_script_without_declarations_creates_no_globals() {
    let mut runtime = JsRuntime::new().expect("runtime");
    eval(
        &mut runtime,
        "for (let index = 0; index < 1; index += 1) {}",
    );
    assert_eq!(eval(&mut runtime, "typeof window.index"), "undefined");
    assert_eq!(
        eval(&mut runtime, "typeof window.index === 'undefined'"),
        "true"
    );
}

#[test]
fn an_existing_global_property_wins_over_mirroring() {
    let mut runtime = JsRuntime::new().expect("runtime");
    eval(&mut runtime, "var Value = 'object';");
    eval(&mut runtime, "let Value2 = 'lexical';");
    assert_eq!(eval(&mut runtime, "window.Value"), "object");
    assert_eq!(eval(&mut runtime, "window.Value2"), "lexical");
}
