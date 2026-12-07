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

/// Records the receiver (`this`) passed by inherited getters and setters.
struct Receiver;

impl Host for Receiver {
    fn call(&self, id: u32, this: &Value, args: &[Value]) -> Option<Value> {
        match id {
            100 => match this {
                Value::Object(id) => Some(Value::Number(f64::from(*id))),
                _ => Some(Value::Undefined),
            },
            101 => {
                if let Value::Object(id) = this {
                    LAST_SETTER_RECEIVER.store(*id, std::sync::atomic::Ordering::SeqCst);
                    // Native setters receive (property name, assigned value).
                    LAST_SETTER_ARGUMENT.store(
                        args[1].to_number() as u32,
                        std::sync::atomic::Ordering::SeqCst,
                    );
                }
                Some(Value::Undefined)
            }
            102 => Some(Value::Number(42.0)),
            _ => None,
        }
    }
}

#[test]
fn sloppy_assignment_updates_existing_global_properties() {
    let mut interpreter = Interpreter::new(Budget::default());
    // A property created on the global object (no lexical binding) must be
    // updated by a bare assignment, not shadowed by a new binding.
    let value = interpreter
        .eval(
            "globalThis.counter = 1; counter = 2; globalThis.counter;",
            "<host>",
        )
        .unwrap();
    assert_eq!(value, Value::Number(2.0));
}

#[test]
fn global_getters_resolve_as_bare_identifiers_and_window_properties() {
    let mut interpreter = Interpreter::new(Budget::default());
    interpreter.set_host(Box::new(Receiver));
    let global = interpreter.eval("globalThis", "<host>").unwrap();
    let Value::Object(global) = global else {
        panic!("globalThis must be an object");
    };
    // Like the web, `window` is the global object and globals are accessors on it.
    interpreter.define_global_value("window", Value::Object(global));
    interpreter.define_getter(global, "answer", 102).unwrap();
    interpreter.define_global_value("shared", Value::Number(7.0));
    assert_eq!(
        interpreter.eval("answer", "<host>").unwrap(),
        Value::Number(42.0)
    );
    assert_eq!(
        interpreter.eval("window.answer", "<host>").unwrap(),
        Value::Number(42.0)
    );
    assert_eq!(
        interpreter.eval("globalThis.shared", "<host>").unwrap(),
        Value::Number(7.0)
    );
}

#[test]
fn prototype_getters_receive_the_inheriting_object_as_this() {
    let mut interpreter = Interpreter::new(Budget::default());
    interpreter.set_host(Box::new(Receiver));
    let prototype = interpreter.create_object();
    interpreter.define_getter(prototype, "owner", 100).unwrap();
    let child = interpreter.create_object_with_prototype(prototype);
    interpreter.define_global_value("child", Value::Object(child));
    let value = interpreter.eval("child.owner", "<host>").unwrap();
    assert_eq!(value, Value::Number(f64::from(child)));
}

static LAST_SETTER_RECEIVER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static LAST_SETTER_ARGUMENT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

#[test]
fn prototype_setters_receive_the_inheriting_object_as_this() {
    let mut interpreter = Interpreter::new(Budget::default());
    interpreter.set_host(Box::new(Receiver));
    let prototype = interpreter.create_object();
    interpreter.define_setter(prototype, "target", 101).unwrap();
    let child = interpreter.create_object_with_prototype(prototype);
    interpreter.define_global_value("child", Value::Object(child));
    interpreter.eval("child.target = 5", "<host>").unwrap();
    // The setter sees the child as `this` and the assigned value as its argument.
    assert_eq!(
        LAST_SETTER_RECEIVER.load(std::sync::atomic::Ordering::SeqCst),
        child
    );
    assert_eq!(
        LAST_SETTER_ARGUMENT.load(std::sync::atomic::Ordering::SeqCst),
        5
    );
}
