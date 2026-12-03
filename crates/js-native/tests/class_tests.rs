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

#[test]
fn ordinary_functions_get_an_own_prototype_object() {
    // ECMA-262 §10.2.4: every ordinary function has a `prototype` object whose
    // `constructor` points back to the function. The WebIDL preludes rely on
    // this to install methods (`SearchParams.prototype.append = ...`).
    let value = megi_js_native::eval(
        "function F() {}; return [typeof F.prototype, F.prototype.constructor === F].join('|');",
    )
    .expect("eval");
    assert_eq!(value.to_js_string(), "object|true");
}

#[test]
fn prototype_methods_are_visible_on_instances() {
    let value = megi_js_native::eval(
        "function Box(v){this.v=v;} Box.prototype.get=function(){return this.v;}; return new Box(7).get();"
    ).expect("eval");
    assert_eq!(value, megi_js_native::Value::Number(7.0));
}
