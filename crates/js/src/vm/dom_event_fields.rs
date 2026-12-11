//! Structured UI-event fields written onto event objects at dispatch
//! (keyboard/mouse/input/animation details). Split from `dom_events`
//! for the per-file size cap.

use std::sync::{Arc, Mutex, PoisonError};

use super::Vm;
use super::dom_events::UiEventFields;
use super::dom_host_state::{NativeHostState, install_accessor, resolve_listener_target};
use super::heap::Heap;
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
    let ty = args
        .first()
        .map_or_else(String::new, |v| v.format(&vm.heap));
    let (capture, passive, once, signal) = listener_options(args.get(2), &vm.heap);
    // WebIDL EventListener conversion: null/undefined are no-ops; a
    // callable or an object with a callable `handleEvent` registers;
    // anything else is a TypeError.
    let (func, this_obj) = match resolve_listener_callback(vm, args.get(1).copied()) {
        ListenerCallback::None => return Value::Undefined,
        ListenerCallback::Throw => {
            super::dom_interfaces::throw_named(
                vm,
                "TypeError",
                "Failed to execute 'addEventListener' on 'EventTarget': parameter 2 is not of type 'EventListener'.",
            );
            return Value::Undefined;
        }
        ListenerCallback::Call(func, this_obj) => (func, this_obj),
    };
    let (signal_obj, signal_id) = match signal {
        Some(Value::Obj(signal)) => {
            let aborted = super::dom_host_state::prop_by_name(signal, "aborted", &vm.heap)
                .is_some_and(|v| v.to_bool(&vm.heap));
            if aborted {
                return Value::Undefined;
            }
            let signal_id =
                super::dom_host_state::prop_by_name(signal, "__megi_signal_id", &vm.heap).and_then(
                    |v| match v {
                        Value::Int(n) if n >= 0 => Some(n as u32),
                        Value::Num(n) if n >= 0.0 => Some(n as u32),
                        _ => None,
                    },
                );
            (Some(signal), signal_id)
        }
        _ => (None, None),
    };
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
    if !entries
        .iter()
        .any(|e| e.func == func && e.capture == capture && e.this_obj == this_obj)
    {
        entries.push(super::dom_host_state::ListenerEntry {
            func,
            capture,
            passive,
            once,
            signal_obj,
            signal_id,
            this_obj,
        });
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
    let (func, this_obj) = match resolve_listener_callback(vm, args.get(1).copied()) {
        ListenerCallback::None => return Value::Undefined,
        ListenerCallback::Throw => {
            super::dom_interfaces::throw_named(
                vm,
                "TypeError",
                "Failed to execute 'removeEventListener' on 'EventTarget': parameter 2 is not of type 'EventListener'.",
            );
            return Value::Undefined;
        }
        ListenerCallback::Call(func, this_obj) => (func, this_obj),
    };
    let (capture, _, _, _) = listener_options(args.get(2), &vm.heap);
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
        entries.retain(|e| !(e.func == func && e.capture == capture && e.this_obj == this_obj));
    }
    Value::Undefined
}

enum ListenerCallback {
    None,
    Throw,
    Call(super::value::FuncId, Option<ObjId>),
}

/// WebIDL `EventListener?` conversion shared by add/removeEventListener.
fn resolve_listener_callback(vm: &Vm, callback: Option<Value>) -> ListenerCallback {
    match callback {
        None | Some(Value::Undefined | Value::Null) => ListenerCallback::None,
        Some(Value::Func(func)) => ListenerCallback::Call(func, None),
        Some(Value::Obj(obj)) => {
            match super::dom_host_state::prop_by_name(obj, "handleEvent", &vm.heap) {
                Some(Value::Func(func)) => ListenerCallback::Call(func, Some(obj)),
                _ => ListenerCallback::Throw,
            }
        }
        Some(_) => ListenerCallback::Throw,
    }
}

/// Parses the `options` argument (boolean capture or dictionary):
/// returns (capture, passive, once, signal).
fn listener_options(
    option: Option<&Value>,
    heap: &super::heap::Heap,
) -> (bool, bool, bool, Option<Value>) {
    match option {
        Some(Value::Bool(b)) => (*b, false, false, None),
        Some(Value::Obj(obj)) => {
            let flag = |name: &str| {
                super::dom_host_state::prop_by_name(*obj, name, heap)
                    .is_some_and(|v| v.to_bool(heap))
            };
            let signal = super::dom_host_state::prop_by_name(*obj, "signal", heap);
            (flag("capture"), flag("passive"), flag("once"), signal)
        }
        _ => (false, false, false, None),
    }
}

/// Per-tag IDL accessors installed on tag prototypes: script `text`/
/// `noModule` reflections and image `naturalWidth`/`naturalHeight`.
pub(super) fn install_tag_accessors(heap: &mut Heap, tag_proto: ObjId, tag: &str) {
    match tag {
        "script" => {
            install_accessor(heap, tag_proto, "text", Some(617), Some(618));
            install_accessor(heap, tag_proto, "noModule", Some(619), Some(620));
        }
        "img" => {
            // accessors 1073/1074 = ID_IMG_NATURAL_WIDTH/HEIGHT_GET
            install_accessor(heap, tag_proto, "naturalWidth", Some(1073), None);
            install_accessor(heap, tag_proto, "naturalHeight", Some(1074), None);
        }
        "input" => {
            install_accessor(heap, tag_proto, "validity", Some(1077), None);
            for (name, id) in [("checkValidity", 1078_u16), ("setCustomValidity", 1079)] {
                let key = heap.intern(name);
                heap.set_prop(tag_proto, key, Value::NativeFunc(id));
            }
        }
        "form" => {
            let key = heap.intern("requestSubmit");
            heap.set_prop(tag_proto, key, Value::NativeFunc(1080));
        }
        _ => {}
    }
}
