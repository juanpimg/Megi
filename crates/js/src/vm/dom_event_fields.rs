//! Structured UI-event fields written onto event objects at dispatch
//! (keyboard/mouse/input/animation details). Split from `dom_events`
//! for the per-file size cap.

use std::sync::{Arc, Mutex, PoisonError};

use super::Vm;
use super::dom_events::UiEventFields;
use super::dom_host_state::{NativeHostState, resolve_listener_target};
use super::value::{ObjId, Value};

pub(super) fn apply_extra_fields(vm: &mut Vm, ev: ObjId, extra: &UiEventFields) {
    match extra {
        UiEventFields::Simple | UiEventFields::Focus => {}
        UiEventFields::Keyboard {
            key,
            code,
            ctrl_key,
            shift_key,
            alt_key,
            meta_key,
            repeat,
        } => {
            set_str(vm, ev, "key", key);
            set_str(vm, ev, "code", code);
            set_bool(vm, ev, "ctrlKey", *ctrl_key);
            set_bool(vm, ev, "shiftKey", *shift_key);
            set_bool(vm, ev, "altKey", *alt_key);
            set_bool(vm, ev, "metaKey", *meta_key);
            set_bool(vm, ev, "repeat", *repeat);
        }
        UiEventFields::Input { data, input_type } => {
            if let Some(d) = data {
                set_str(vm, ev, "data", d);
            } else {
                let k = vm.heap.intern("data");
                vm.heap.set_prop(ev, k, Value::Null);
            }
            set_str(vm, ev, "inputType", input_type);
        }
        UiEventFields::Composition { data } => set_str(vm, ev, "data", data),
        UiEventFields::Animation {
            animation_name,
            elapsed_time,
            pseudo_element,
        } => {
            set_str(vm, ev, "animationName", animation_name);
            let ek = vm.heap.intern("elapsedTime");
            vm.heap.set_prop(ev, ek, Value::from_f64(*elapsed_time));
            set_str(vm, ev, "pseudoElement", pseudo_element);
        }
        UiEventFields::Transition {
            property_name,
            elapsed_time,
            pseudo_element,
        } => {
            set_str(vm, ev, "propertyName", property_name);
            let ek = vm.heap.intern("elapsedTime");
            vm.heap.set_prop(ev, ek, Value::from_f64(*elapsed_time));
            set_str(vm, ev, "pseudoElement", pseudo_element);
        }
    }
}

pub(super) fn set_str(vm: &mut Vm, obj: ObjId, key: &str, val: &str) {
    let k = vm.heap.intern(key);
    let v = vm.heap.intern(val);
    vm.heap.set_prop(obj, k, Value::Str(v));
}

pub(super) fn set_bool(vm: &mut Vm, obj: ObjId, key: &str, val: bool) {
    let k = vm.heap.intern(key);
    vm.heap.set_prop(obj, k, Value::Bool(val));
}

pub(super) fn add_listener(
    vm: &mut Vm,
    state: &Arc<Mutex<NativeHostState>>,
    this_val: Value,
    args: &[Value],
) -> Value {
    let Some(Value::Func(func)) = args.get(1).copied() else {
        return Value::Undefined;
    };
    let ty = args
        .first()
        .map_or_else(String::new, |v| v.format(&vm.heap));
    let capture = listener_capture(args.get(2), &vm.heap);
    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
    // Worker objects carry __wid: their listeners live in
    // worker_listeners (they are not DOM nodes).
    if let Value::Obj(wid_obj) = this_val
        && super::dom_host_state::prop_by_name(wid_obj, "__wid", &vm.heap).is_some()
    {
        let entries = st.worker_listeners.entry(wid_obj).or_default();
        if !entries.iter().any(|(t, f)| t == &ty && *f == func) {
            entries.push((ty, func));
        }
        return Value::Undefined;
    }
    let target = resolve_listener_target(this_val, &st, &vm.heap);
    let entries = st.listeners.entry((target, ty)).or_default();
    // DOM §2.5: duplicate (type, callback, capture) is ignored.
    if !entries.iter().any(|(f, c)| *f == func && *c == capture) {
        entries.push((func, capture));
    }
    Value::Undefined
}

pub(super) fn remove_listener(
    vm: &mut Vm,
    state: &Arc<Mutex<NativeHostState>>,
    this_val: Value,
    args: &[Value],
) -> Value {
    // removeEventListener(type, callback, options)
    let ty = args
        .first()
        .map_or_else(String::new, |v| v.format(&vm.heap));
    if let Some(Value::Func(func)) = args.get(1).copied() {
        let capture = listener_capture(args.get(2), &vm.heap);
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Value::Obj(wid_obj) = this_val
            && super::dom_host_state::prop_by_name(wid_obj, "__wid", &vm.heap).is_some()
        {
            if let Some(entries) = st.worker_listeners.get_mut(&wid_obj) {
                entries.retain(|(t, f)| !(*t == ty && *f == func));
            }
            return Value::Undefined;
        }
        let target = resolve_listener_target(this_val, &st, &vm.heap);
        if let Some(entries) = st.listeners.get_mut(&(target, ty)) {
            entries.retain(|(f, c)| !(*f == func && *c == capture));
        }
    }
    Value::Undefined
}

fn listener_capture(option: Option<&Value>, heap: &super::heap::Heap) -> bool {
    match option {
        Some(Value::Bool(b)) => *b,
        Some(Value::Obj(obj)) => super::dom_host_state::prop_by_name(*obj, "capture", heap)
            .is_some_and(|v| v.to_bool(heap)),
        _ => false,
    }
}
