//! Structured UI-event fields written onto event objects at dispatch
//! (keyboard/mouse/input/animation details). Split from `dom_events`
//! for the per-file size cap.

use super::Vm;
use super::dom_events::UiEventFields;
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
