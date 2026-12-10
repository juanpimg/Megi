//! Promise objects for the native VM: `Promise.resolve(...).then(...).catch(...)`
//! plus the pending/settlement machinery async functions rely on.
//!
//! A promise is an object holding its settlement in `__value` (absent while
//! pending) and a rejection marker in `__rejected`; `then` queues the callback
//! in `Vm.microtasks`, drained by `Vm::run_timers()`. Reactions registered on a
//! pending promise are kept in `Vm.promise_subscribers` and queued when it
//! settles (ECMA-262 §27.2.5).

use super::exec::Vm;
use super::exec_async::{Microtask, PromiseSubscriber};
use super::heap::Heap;
use super::value::{ObjId, StrId, Value};

/// Marker native id for `Promise.reject`, dispatched locally because the
/// central native table lives in `exec_builtins.rs`.
pub(super) const PROMISE_REJECT: u16 = 0xFFF0;

/// Dispatches ids 99 (`Promise.resolve`), 100 (`then`), 101 (executor
/// factory), 111 (`Promise.all`) and 500 (`catch`).
pub(super) fn promise_builtin(id: u16, this_val: Value, args: &[Value], vm: &mut Vm) -> Value {
    match id {
        99 => fulfilled(args.first().copied().unwrap_or(Value::Undefined), vm),
        101 => {
            let Some(Value::Func(executor)) = args.first().copied() else {
                return Value::Undefined;
            };
            // ECMA-262 §27.2.3: a real pending promise whose resolve/reject
            // are bound natives settle it whenever they are called (from
            // the executor or later, e.g. a timer callback); an executor
            // throw rejects it.
            let promise = vm.new_pending_promise();
            let resolve = vm.wrap_native_bound(102, None, vec![Value::Obj(promise)]);
            let reject = vm.wrap_native_bound(103, None, vec![Value::Obj(promise)]);
            vm.call_callback(executor, vec![resolve, reject]);
            if let Some(error) = vm.last_error.take() {
                let value = match error {
                    super::token::VmError::Thrown(value) => value,
                    other => Value::Str(vm.heap.intern(&other.to_string())),
                };
                vm.settle_promise(promise, value, true);
            }
            Value::Obj(promise)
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
    let Value::Obj(parent_id) = parent else {
        return Value::Undefined;
    };
    let child = vm.new_pending_promise();
    match promise_state(&vm.heap, parent_id) {
        Some((value, rejected)) => {
            let handler = if rejected { on_rejected } else { on_fulfilled };
            if let Value::Func(func) = handler {
                vm.microtasks.push_back(Microtask::Callback {
                    func,
                    source: Some(parent_id),
                    args: vec![value],
                    promise: Some(child),
                });
            } else {
                vm.settle_promise(child, value, rejected);
            }
        }
        None => {
            vm.promise_subscribers
                .entry(parent_id)
                .or_default()
                .push(PromiseSubscriber::Then {
                    on_fulfilled,
                    on_rejected,
                    child,
                });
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

/// Settlement of an object: `Some((value, rejected))` once settled.
pub(crate) fn promise_state(heap: &Heap, id: ObjId) -> Option<(Value, bool)> {
    let value = property(Value::Obj(id), "__value", heap)?;
    let rejected = property(Value::Obj(id), "__rejected", heap)
        .is_some_and(|value| matches!(value, Value::Bool(true)));
    Some((value, rejected))
}

/// True for a promise this VM created that has not settled yet.
pub(crate) fn is_pending_our_promise(heap: &Heap, id: ObjId) -> bool {
    property(Value::Obj(id), "__value", heap).is_none()
        && matches!(
            property(Value::Obj(id), "then", heap),
            Some(Value::NativeFunc(100))
        )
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

/// A fulfilled promise linked to `Promise.prototype`.
pub(crate) fn fulfilled(value: Value, vm: &mut Vm) -> Value {
    let promise = vm.new_pending_promise();
    vm.settle_promise(promise, value, false);
    Value::Obj(promise)
}

fn install_then_catch(obj: ObjId, heap: &mut Heap) {
    let then_key = heap.intern("then");
    heap.set_prop(obj, then_key, Value::NativeFunc(100));
    let catch_key = heap.intern("catch");
    heap.set_prop(obj, catch_key, Value::NativeFunc(500));
}

impl Vm {
    /// Properties of the `Promise` constructor object. The prototype object and
    /// `reject` are served here; everything else stays in `native_func_prop`.
    pub(super) fn promise_ctor_prop(&mut self, key: StrId) -> Value {
        let name = self.heap.get_str(key).to_owned();
        match name.as_str() {
            "prototype" => Value::Obj(self.promise_prototype()),
            "reject" => Value::NativeFunc(PROMISE_REJECT),
            _ => self.native_func_prop(101, key),
        }
    }

    /// Shared `Promise.prototype`, created on first access.
    pub(super) fn promise_prototype(&mut self) -> ObjId {
        if let Some(id) = self.promise_proto {
            return id;
        }
        let id = self.heap.alloc_object(None);
        self.promise_proto = Some(id);
        id
    }

    /// A pending promise inheriting from `Promise.prototype`.
    pub(super) fn new_pending_promise(&mut self) -> ObjId {
        let proto = self.promise_prototype();
        let obj = self.heap.alloc_object(Some(proto));
        install_then_catch(obj, &mut self.heap);
        obj
    }

    /// Settles a promise once and queues every registered reaction.
    pub(crate) fn settle_promise(&mut self, promise: ObjId, value: Value, rejected: bool) {
        let value_key = self.heap.intern("__value");
        // Own settlement slot only: a `Promise.prototype.__value` must not make
        // every promise look settled.
        if property(Value::Obj(promise), "__value", &self.heap).is_some() {
            return;
        }
        self.heap.set_prop(promise, value_key, value);
        if rejected {
            let flag = self.heap.intern("__rejected");
            self.heap.set_prop(promise, flag, Value::Bool(true));
        }
        let Some(subscribers) = self.promise_subscribers.remove(&promise) else {
            return;
        };
        for subscriber in subscribers {
            match subscriber {
                PromiseSubscriber::Then {
                    on_fulfilled,
                    on_rejected,
                    child,
                } => {
                    let handler = if rejected { on_rejected } else { on_fulfilled };
                    if let Value::Func(func) = handler {
                        self.microtasks.push_back(Microtask::Callback {
                            func,
                            source: Some(promise),
                            args: Vec::new(),
                            promise: Some(child),
                        });
                    } else {
                        self.settle_promise(child, value, rejected);
                    }
                }
                PromiseSubscriber::Resume(continuation) => {
                    self.microtasks.push_back(Microtask::Resume(continuation));
                }
                PromiseSubscriber::Adopt(target) => {
                    self.settle_promise(target, value, rejected);
                }
            }
        }
    }

    /// Resolves `target` with a callback result, adopting a returned promise
    /// (ECMA-262 §27.2.5.3).
    pub(super) fn resolve_promise_with(&mut self, target: ObjId, value: Value) {
        if let Value::Obj(id) = value {
            if let Some((inner, rejected)) = promise_state(&self.heap, id) {
                self.settle_promise(target, inner, rejected);
                return;
            }
            if is_pending_our_promise(&self.heap, id) {
                self.promise_subscribers
                    .entry(id)
                    .or_default()
                    .push(PromiseSubscriber::Adopt(target));
                return;
            }
        }
        self.settle_promise(target, value, false);
    }

    /// `Promise.reject(value)`, dispatched from `exec_call` for
    /// [`PROMISE_REJECT`].
    pub(super) fn call_promise_reject(
        &mut self,
        base: usize,
        dst: u16,
        args_begin: usize,
        argc: usize,
    ) {
        let value = if argc == 0 {
            Value::Undefined
        } else {
            self.regs[args_begin]
        };
        let promise = self.new_pending_promise();
        self.settle_promise(promise, value, true);
        self.regs[base + dst as usize] = Value::Obj(promise);
    }
}
