//! Host bridge: property accessors, callable functions, exceptions and
//! callbacks queued by the embedder.

use std::sync::{Arc, Mutex};

use megi_js_native::{Budget, Host, Interpreter, Value};

/// Shared host state: values written through setters and callbacks queued by
/// native functions, recorded for assertions after evaluation.
#[derive(Default)]
struct State {
    stored: Option<String>,
    callbacks: Vec<(Value, Vec<Value>)>,
    ran: Vec<String>,
}

struct BridgeHost {
    state: Arc<Mutex<State>>,
}

impl Host for BridgeHost {
    fn call(&self, id: u32, _this: &Value, args: &[Value]) -> Option<Value> {
        let mut state = self.state.lock().expect("host state");
        match id {
            // Property getter: returns the value stored by the setter.
            100 => Some(Value::String(
                state.stored.clone().unwrap_or_else(|| "unset".into()),
            )),
            // Property setter: receives `(property_name, assigned_value)`.
            101 => {
                state.stored = Some(args.get(1).map(Value::to_js_string).unwrap_or_default());
                Some(Value::Undefined)
            }
            // Queues a callable host callback for after the program.
            102 => {
                state
                    .callbacks
                    .push((Value::Native(103), vec![Value::String("queued".into())]));
                Some(Value::Undefined)
            }
            // The queued callback records its argument.
            103 => {
                state
                    .ran
                    .push(args.first().map(Value::to_js_string).unwrap_or_default());
                Some(Value::Undefined)
            }
            _ => None,
        }
    }

    fn call_result(&self, id: u32, this: &Value, args: &[Value]) -> Result<Option<Value>, Value> {
        if id == 200 {
            // ECMA-262 §13.5 / §9.2: a host callback may throw any JS value.
            return Err(Value::String("kaboom".into()));
        }
        Ok(self.call(id, this, args))
    }

    fn take_callbacks(&self) -> Vec<(Value, Vec<Value>)> {
        std::mem::take(&mut self.state.lock().expect("host state").callbacks)
    }
}

fn interpreter() -> (Interpreter, Arc<Mutex<State>>) {
    let state = Arc::new(Mutex::new(State::default()));
    let mut interpreter = Interpreter::new(Budget::default());
    interpreter.set_host(Box::new(BridgeHost {
        state: Arc::clone(&state),
    }));
    (interpreter, state)
}

#[test]
fn host_getter_and_setter_round_trip() {
    let (mut interpreter, _state) = interpreter();
    let object = interpreter.create_object();
    interpreter
        .define_getter(object, "value", 100)
        .expect("getter");
    interpreter
        .define_setter(object, "value", 101)
        .expect("setter");
    interpreter.define_global_value("host", Value::Object(object));
    let result = interpreter
        .eval("host.value = 'written'; host.value", "<bridge>")
        .expect("accessor evaluation");
    assert_eq!(result, Value::String("written".into()));
}

#[test]
fn host_thrown_values_are_catchable_js_exceptions() {
    let (mut interpreter, _state) = interpreter();
    interpreter.define_native("boom", 200);
    let result = interpreter
        .eval(
            "var caught = ''; try { boom(); } catch (error) { caught = error; } caught",
            "<bridge>",
        )
        .expect("the exception must be caught inside the script");
    assert_eq!(result, Value::String("kaboom".into()));
}

#[test]
fn uncaught_host_exceptions_surface_as_thrown_errors() {
    let (mut interpreter, _state) = interpreter();
    interpreter.define_native("boom", 200);
    let error = interpreter
        .eval("boom();", "<bridge>")
        .expect_err("uncaught host exception must propagate");
    assert_eq!(
        error,
        megi_js_native::JsError::Thrown(Value::String("kaboom".into()))
    );
}

#[test]
fn queued_host_callbacks_run_after_the_program() {
    let (mut interpreter, state) = interpreter();
    interpreter.define_native("queue", 102);
    interpreter.eval("queue();", "<bridge>").expect("queue");
    assert_eq!(
        state.lock().expect("host state").ran.as_slice(),
        ["queued".to_owned()]
    );
}
