//! AbortController/AbortSignal natives for the native VM (split from
//! `dom_xhr_ws` for the per-file size cap).

use std::sync::{Arc, Mutex, PoisonError};

use super::Vm;
use super::VmError;
use super::dom_host_state::{NativeHostState, prop_by_name};
use super::value::{ObjId, Value};

/// Real `abort` Event instance for signal dispatch: Event-prototype
/// chained, marked, targeting the signal.
fn abort_event(vm: &mut Vm, state: &Arc<Mutex<NativeHostState>>, signal: ObjId) -> Value {
    let proto = {
        let st = state.lock().unwrap_or_else(PoisonError::into_inner);
        match prop_by_name(st.node_proto, "__megiProtoEvent", &vm.heap) {
            Some(Value::Obj(proto)) => Some(proto),
            _ => None,
        }
    };
    let ev = vm.heap.alloc_object(proto);
    for (name, value) in [
        ("type", Value::Str(vm.heap.intern("abort"))),
        ("target", Value::Obj(signal)),
        ("__megi_event", Value::Bool(true)),
        ("bubbles", Value::Bool(false)),
        ("cancelable", Value::Bool(false)),
        ("defaultPrevented", Value::Bool(false)),
        ("eventPhase", Value::Int(0)),
    ] {
        let key = vm.heap.intern(name);
        vm.heap.set_prop(ev, key, value);
    }
    Value::Obj(ev)
}

/// AbortController/AbortSignal natives (621/622/663/665): controller
/// construction, abort with listener removal + synchronous dispatch, and
/// signal listener registration (late registration notified immediately).
pub(super) fn handle_abort_api(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    vm: &mut Vm,
) -> Value {
    match id {
        621 => {
            // AbortController constructor (DOM §4.1): { signal, abort() }.
            let signal = vm.heap.alloc_object(None);
            let aborted_key = vm.heap.intern("aborted");
            vm.heap.set_prop(signal, aborted_key, Value::Bool(false));
            for (name, mid) in [
                ("addEventListener", 663_u16),
                ("removeEventListener", 665),
                ("throwIfAborted", 1082),
            ] {
                let key = vm.heap.intern(name);
                vm.heap.set_prop(signal, key, Value::NativeFunc(mid));
            }
            let controller = vm.heap.alloc_object(None);
            let signal_key = vm.heap.intern("signal");
            vm.heap.set_prop(controller, signal_key, Value::Obj(signal));
            let abort_key = vm.heap.intern("abort");
            vm.heap
                .set_prop(controller, abort_key, Value::NativeFunc(622));
            Value::Obj(controller)
        }
        622 => {
            if let Value::Obj(controller) = this_val
                && let Some(Value::Obj(signal)) = prop_by_name(controller, "signal", &vm.heap)
            {
                let aborted_key = vm.heap.intern("aborted");
                vm.heap.set_prop(signal, aborted_key, Value::Bool(true));
                let reason_key = vm.heap.intern("reason");
                let reason = args
                    .first()
                    .copied()
                    .unwrap_or_else(|| Value::Str(vm.heap.intern("AbortError")));
                vm.heap.set_prop(signal, reason_key, reason);
                // DOM §4.1: aborting removes every listener registered with
                // this signal, then dispatches a real abort Event to the
                // signal's own listeners (synchronously, like the prelude).
                let listeners = {
                    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                    for list in st.listeners.values_mut() {
                        list.retain(|entry| entry.signal_obj != Some(signal));
                    }
                    st.signal_listeners
                        .get(&signal)
                        .cloned()
                        .unwrap_or_default()
                };
                if !listeners.is_empty() {
                    let ev = abort_event(vm, state, signal);
                    for func in listeners {
                        vm.call_callback_with_this(func, Value::Obj(signal), vec![ev]);
                        let _ = vm.last_error.take();
                    }
                }
            }
            Value::Undefined
        }
        663 => {
            // AbortSignal.addEventListener("abort", fn) (native fallback;
            // the prelude AbortSignal normally replaces this).
            if let (Value::Obj(signal), Some(Value::Func(func))) = (this_val, args.get(1).copied())
            {
                let ty = args
                    .first()
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                if ty == "abort" {
                    let aborted = prop_by_name(signal, "aborted", &vm.heap)
                        .is_some_and(|v| v.to_bool(&vm.heap));
                    if aborted {
                        // Registered after abort: notified immediately with
                        // a real abort Event (the prelude does the same).
                        let ev = abort_event(vm, state, signal);
                        vm.call_callback_with_this(func, Value::Obj(signal), vec![ev]);
                        let _ = vm.last_error.take();
                    } else {
                        state
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .signal_listeners
                            .entry(signal)
                            .or_default()
                            .push(func);
                    }
                }
            }
            Value::Undefined
        }
        665 => {
            if let (Value::Obj(signal), Some(Value::Func(func))) = (this_val, args.get(1).copied())
            {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(list) = st.signal_listeners.get_mut(&signal) {
                    list.retain(|f| *f != func);
                }
            }
            Value::Undefined
        }
        1082 => {
            // AbortSignal.throwIfAborted() (DOM §4.1): no-op unless aborted,
            // then throw the reason as an AbortError-shaped error.
            if let Value::Obj(signal) = this_val {
                let aborted =
                    prop_by_name(signal, "aborted", &vm.heap).is_some_and(|v| v.to_bool(&vm.heap));
                if aborted {
                    match prop_by_name(signal, "reason", &vm.heap) {
                        Some(reason @ Value::Obj(_)) => {
                            vm.last_error = Some(VmError::Thrown(reason));
                        }
                        Some(Value::Str(sid)) => {
                            let reason = vm.heap.get_str(sid);
                            let name = if reason.contains("Timeout") {
                                "TimeoutError"
                            } else {
                                "AbortError"
                            };
                            super::dom_interfaces::throw_named(
                                vm,
                                name,
                                "The operation was aborted",
                            );
                        }
                        _ => {
                            super::dom_interfaces::throw_named(
                                vm,
                                "AbortError",
                                "The operation was aborted",
                            );
                        }
                    }
                }
            }
            Value::Undefined
        }
        _ => Value::Undefined,
    }
}
