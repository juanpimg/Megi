use megi_js_native::{Budget, Interpreter, Value};

fn number(source: &str) -> f64 {
    match Interpreter::new(Budget::default())
        .eval(source, "test.js")
        .unwrap()
    {
        Value::Number(value) => value,
        other => panic!("expected number, got {other:?}"),
    }
}

#[test]
fn class_methods_and_inheritance() {
    let value = number(
        "class A { hello() { return 1; } } class B extends A { hello() { return super.hello ? 2 : 3; } } var b = new B(); b.hello()",
    );
    assert_eq!(value, 2.0);
}

#[test]
fn instanceof_walks_the_prototype_chain() {
    let value = number("class A {} class B extends A {} var b = new B(); b instanceof A ? 1 : 0");
    assert_eq!(value, 1.0);
}

#[test]
fn static_methods_are_on_the_constructor() {
    let value = number("class A { static answer() { return 42; } } A.answer()");
    assert_eq!(value, 42.0);
}
