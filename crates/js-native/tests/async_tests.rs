use megi_js_native::{Budget, Interpreter, Value};

fn eval(source: &str) -> Value {
    Interpreter::new(Budget::default())
        .eval(source, "test.js")
        .unwrap()
}

#[test]
fn async_function_returns_a_promise() {
    assert!(matches!(
        eval("async function f() { return 7; } f()"),
        Value::Promise(_)
    ));
}

#[test]
fn await_reads_a_resolved_promise() {
    assert!(matches!(
        eval(
            "async function f() { return await Promise.resolve(5); } f().then(function (v) { return v + 1; })"
        ),
        Value::Promise(_)
    ));
}
