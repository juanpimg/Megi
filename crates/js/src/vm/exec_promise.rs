//! Minimal `Promise.resolve(...).then(...).catch(...)` for the native VM.
//!
//! A Promise is an object holding its value in `__value`; `then` queues the
//! callback in `Vm.microtasks`, drained by `Vm::run_timers()`. A rejected
//! promise is marked with `__rejected` so the second `then` argument or
//! `catch` receives the failure value (ECMA-262 §27.2.5).

use super::heap::Heap;
use super::value::ObjId;
use super::value::Value;

use super::Vm;

/// Dispatches ids 99 (`Promise.resolve`), 100 (`then`), 101 (executor
/// factory), 111 (`Promise.all`) and 112 (`catch`).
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
        500 => promise_then(
            this_val,
            Value::Undefined,
            args.first().copied().unwrap_or(Value::Undefined),
            vm,
        ),
        100 => promise_then(
            this_val,
            args.first().copied().unwrap_or(Value::Undefined),
            args.get(1).copied().unwrap_or(Value::Undefined),
            vm,
        ),
        _ => Value::Undefined,
    }
}

/// ECMA-262 §27.2.5.4/§27.2.5.7: `then` and `catch` both return a child
/// promise and queue the appropriate callback on the parent's settlement.
pub(super) fn promise_then(
    parent: Value,
    on_fulfilled: Value,
    on_rejected: Value,
    vm: &mut Vm,
) -> Value {
    let Some(value) = property(parent, "__value", &vm.heap) else {
        return Value::Undefined;
    };
    let child = match fulfilled(Value::Undefined, vm) {
        Value::Obj(id) => id,
        _ => return Value::Undefined,
    };
    let rejected = property(parent, "__rejected", &vm.heap)
        .is_some_and(|value| matches!(value, Value::Bool(true)));
    let callback = match (rejected, on_rejected, on_fulfilled) {
        (true, Value::Func(func), _) => Some((func, vec![value])),
        (false, _, Value::Func(func)) => Some((func, Vec::new())),
        _ => None,
    };
    match (callback, parent) {
        (Some((func, callback_args)), Value::Obj(source)) => {
            vm.microtasks.push_back(super::exec::Microtask {
                func,
                source: Some(source),
                args: callback_args,
                promise: Some(child),
            });
        }
        _ => {
            // §27.2.5.4: without a handler for the current state the child
            // adopts the parent's settlement, including rejection.
            let key = vm.heap.intern("__value");
            vm.heap.set_prop(child, key, value);
            if rejected {
                let flag = vm.heap.intern("__rejected");
                vm.heap.set_prop(child, flag, Value::Bool(true));
            }
        }
    }
    Value::Obj(child)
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

/// ECMA-262 §27.2.1: a rejected promise for provider/network failures.
pub(super) fn rejected(value: Value, heap: &mut Heap) -> Value {
    let obj = heap.alloc_object(None);
    let value_key = heap.intern("__value");
    heap.set_prop(obj, value_key, value);
    let rejected_key = heap.intern("__rejected");
    heap.set_prop(obj, rejected_key, Value::Bool(true));
    install_then_catch(obj, heap);
    Value::Obj(obj)
}

fn fulfilled(value: Value, vm: &mut Vm) -> Value {
    let obj = vm.heap.alloc_object(None);
    let value_key = vm.heap.intern("__value");
    vm.heap.set_prop(obj, value_key, value);
    install_then_catch(obj, &mut vm.heap);
    Value::Obj(obj)
}

fn install_then_catch(obj: ObjId, heap: &mut Heap) {
    let then_key = heap.intern("then");
    heap.set_prop(obj, then_key, Value::NativeFunc(100));
    let catch_key = heap.intern("catch");
    heap.set_prop(obj, catch_key, Value::NativeFunc(500));
}
