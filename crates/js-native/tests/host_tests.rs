use megi_js_native::{Budget, Host, Interpreter, Value};

struct Echo;

impl Host for Echo {
    fn call(&self, id: u32, _this: &Value, args: &[Value]) -> Option<Value> {
        match id {
            100 => Some(Value::Number(args[0].to_number() * 2.0)),
            _ => None,
        }
    }
}

#[test]
fn host_functions_are_reachable_from_native_scripts() {
    let mut interpreter = Interpreter::new(Budget::default());
    interpreter.set_host(Box::new(Echo));
    interpreter.define_native("double", 100);
    let value = interpreter.eval("double(21)", "<host>").unwrap();
    assert_eq!(value, Value::Number(42.0));
}
