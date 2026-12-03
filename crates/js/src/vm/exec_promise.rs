//! Minimal `Promise.resolve(...).then(...)` for the native VM (M-JS3).
//!
//! A Promise is an object holding its value in `__value`; `then` queues the
//! callback in `Vm.microtasks`, drained by `Vm::run_timers()`. The parser does
//! not yet support `new`, so the executor form is not available here.

use super::heap::Heap;
use super::value::{FuncId, Value};

use super::Vm;

/// Dispatches ids 99 (`Promise.resolve`) and 100 (`then`).
pub(super) fn promise_builtin(id: u16, this_val: Value, args: &[Value], vm: &mut Vm) -> Value {
    match id {
        99 => {
            let value = args.first().copied().unwrap_or(Value::Undefined);
            let obj = vm.heap.alloc_object(None);
            let value_key = vm.heap.intern("__value");
            vm.heap.set_prop(obj, value_key, value);
            let then_key = vm.heap.intern("then");
            vm.heap.set_prop(obj, then_key, Value::NativeFunc(100));
            Value::Obj(obj)
        }
        100 => {
            let Some(value) = property(this_val, "__value", &vm.heap) else {
                return Value::Undefined;
            };
            let Some(Value::Func(func)) = args.first().copied() else {
                return Value::Undefined;
            };
            vm.microtasks.push((func, vec![value]));
            Value::Undefined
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
