use megi_js::JsRuntime;

#[test]
fn class_can_extend_builtin_object_constructor() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let value = runtime
        .eval(
            "class Derived extends Object { constructor() { super(); this.value = 7; } } \
             var instance = new Derived(); \
             instance.value + ':' + (instance instanceof Derived) + ':' + (instance instanceof Object)",
            "extends_builtin.js",
        )
        .expect("class extends builtin");
    assert_eq!(value, "7:true:true");
}
