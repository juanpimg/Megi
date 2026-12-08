//! Minimal `Promise.resolve(...).then(...)` for the native VM (M-JS3).
//!
//! A Promise is an object holding its value in `__value`; `then` queues the
//! callback in `Vm.microtasks`, drained by `Vm::run_timers()`. The parser does
//! not yet support `new`, so the executor form is not available here.

use super::heap::Heap;
use super::value::Value;

use super::Vm;

/// Dispatches ids 99 (`Promise.resolve`), 100 (`then`) and 101 (executor factory).
pub(super) fn promise_builtin(id: u16, this_val: Value, args: &[Value], vm: &mut Vm) -> Value {
    match id {
        99 => fulfilled(args.first().copied().unwrap_or(Value::Undefined), vm),
        101 => {
            let Some(Value::Func(executor)) = args.first().copied() else {
                return Value::Undefined;
            };
            vm.promise_resolution = None;
            vm.call_callback(
                executor,
                vec![Value::NativeFunc(102), Value::NativeFunc(103)],
            );
            let value = vm.promise_resolution.take().unwrap_or(Value::Undefined);
            fulfilled(value, vm)
        }
        111 => {
            let mut values = Vec::new();
            if let Some(Value::Obj(source)) = args.first().copied()
                && let Some(elements) = vm.heap.array_elements(source)
            {
                for value in elements {
                    values.push(property(*value, "__value", &vm.heap).unwrap_or(Value::Undefined));
                }
            }
            let array = vm.heap.alloc_array(values);
            fulfilled(Value::Obj(array), vm)
        }
        100 => {
            let Some(value) = property(this_val, "__value", &vm.heap) else {
                return Value::Undefined;
            };
            // ECMA-262 §27.2.5.4: `then` returns a new promise resolved by the
            // callback's result, so chains (`fetch().then(...).then(...)`) work.
            let child = match fulfilled(Value::Undefined, vm) {
                Value::Obj(id) => id,
                _ => return Value::Undefined,
            };
            match (args.first().copied(), this_val) {
                (Some(Value::Func(func)), Value::Obj(parent)) => {
                    vm.microtasks.push_back(super::exec::Microtask {
                        func,
                        source: Some(parent),
                        args: Vec::new(),
                        promise: Some(child),
                    });
                }
                _ => {
                    let key = vm.heap.intern("__value");
                    vm.heap.set_prop(child, key, value);
                }
            }
            Value::Obj(child)
        }
        _ => Value::Undefined,
    }
}

fn property(value: Value, name: &str, heap: &Heap) -> Option<Value> {
    let Value::Obj(id) = value else {
        return None;
    };
    let obj = heap.object(id)?;
    let shape = heap.shape(obj.shape);
    for (&key, &slot) in &shape.props {
        if heap.get_str(key) == name {
            return obj.slots.get(slot as usize).copied();
        }
    }
    None
}

fn fulfilled(value: Value, vm: &mut Vm) -> Value {
    let obj = vm.heap.alloc_object(None);
    let value_key = vm.heap.intern("__value");
    vm.heap.set_prop(obj, value_key, value);
    let then_key = vm.heap.intern("then");
    vm.heap.set_prop(obj, then_key, Value::NativeFunc(100));
    Value::Obj(obj)
}
