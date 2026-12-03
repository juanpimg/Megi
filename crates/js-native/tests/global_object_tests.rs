use megi_js_native::{Budget, Interpreter, Value};

#[test]
fn window_is_a_writable_object_for_prelude_globals() {
    let mut interpreter = Interpreter::new(Budget::default());
    assert_eq!(
        interpreter
            .eval(
                "window.URLSearchParams = function(){}; typeof window.URLSearchParams",
                "<test>"
            )
            .unwrap(),
        Value::String("function".into())
    );
}

#[test]
fn object_literal_functions_are_callable() {
    let mut interpreter = Interpreter::new(Budget::default());
    assert_eq!(
        interpreter
            .eval("var o={f:function(){return 42}}; o.f()", "<test>")
            .unwrap(),
        Value::Number(42.0)
    );
}

#[test]
fn assigning_to_a_parameter_updates_the_local_binding() {
    let mut interpreter = Interpreter::new(Budget::default());
    assert_eq!(
        interpreter
            .eval("function bump(x){ x = x + 1; return x; } bump(1)", "<test>")
            .unwrap(),
        Value::Number(2.0)
    );
}
