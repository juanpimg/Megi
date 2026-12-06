//! DOM event & structured UI event dispatch for [`super::dom_runtime::DomRuntime`].

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::Document;

use super::dom_host_state::{ListenerTarget, NativeHostState};
use super::dom_runtime::wrap_node;
use super::value::{ObjId, Value};
use super::{Vm, VmError};

/// Structured UI event fields passed from [`super::DomRuntime::dispatch_ui_event_from_host`].
#[derive(Clone, Debug)]
pub enum UiEventFields {
    Simple,
    Keyboard {
        key: String,
        code: String,
        ctrl_key: bool,
        shift_key: bool,
        alt_key: bool,
        meta_key: bool,
        repeat: bool,
    },
    Input {
        data: Option<String>,
        input_type: String,
    },
    Focus,
    Composition {
        data: String,
    },
    Animation {
        animation_name: String,
        elapsed_time: f64,
        pseudo_element: String,
    },
    Transition {
        property_name: String,
        elapsed_time: f64,
        pseudo_element: String,
    },
}

pub(super) struct UiDispatch<'a> {
    pub target: ListenerTarget,
    pub event_type: &'a str,
    pub bubbles: bool,
    pub cancelable: bool,
    pub extra: &'a UiEventFields,
}

pub(super) fn dispatch_ui_event_from_state(
    vm: &mut Vm,
    doc: &Arc<Mutex<Document>>,
    state: &Arc<Mutex<NativeHostState>>,
    spec: UiDispatch<'_>,
) -> Result<bool, VmError> {
    let UiDispatch {
        target,
        event_type,
        bubbles,
        cancelable,
        extra,
    } = spec;
    let mut path = vec![target];
    if bubbles {
        if let ListenerTarget::Node(mut cur) = target {
            let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
            while let Some(parent) = guard.try_node(cur).and_then(|n| n.parent) {
                if parent != guard.root() {
                    path.push(ListenerTarget::Node(parent));
                }
                cur = parent;
            }
            path.push(ListenerTarget::Document);
            path.push(ListenerTarget::Window);
        } else if target == ListenerTarget::Document {
            path.push(ListenerTarget::Window);
        }
    }

    let (global_obj, doc_obj, node_proto, batches) = {
        let st = state.lock().unwrap_or_else(PoisonError::into_inner);
        let batches = path
            .iter()
            .map(|&t| {
                (
                    t,
                    st.listeners
                        .get(&(t, event_type.to_owned()))
                        .cloned()
                        .unwrap_or_default(),
                )
            })
            .collect::<Vec<_>>();
        (st.global_obj, st.doc_obj, st.node_proto, batches)
    };

    let ev = vm.heap.alloc_object(None);
    let target_val = match target {
        ListenerTarget::Window => Value::Obj(global_obj),
        ListenerTarget::Document => Value::Obj(doc_obj),
        ListenerTarget::Node(nid) => wrap_node(nid, node_proto, &mut vm.heap),
    };
    set_str(vm, ev, "type", event_type);
    set_bool(vm, ev, "bubbles", bubbles);
    set_bool(vm, ev, "cancelable", cancelable);
    set_bool(vm, ev, "defaultPrevented", false);
    let tk = vm.heap.intern("target");
    vm.heap.set_prop(ev, tk, target_val);
    let pdk = vm.heap.intern("preventDefault");
    vm.heap.set_prop(ev, pdk, Value::NativeFunc(431));
    let spk = vm.heap.intern("stopPropagation");
    vm.heap.set_prop(ev, spk, Value::NativeFunc(432));
    apply_extra_fields(vm, ev, extra);

    let ev_val = Value::Obj(ev);
    let cur_k = vm.heap.intern("currentTarget");
    let stop_k = vm.heap.intern("__stopped");
    let dpk = vm.heap.intern("defaultPrevented");

    for (loc, funcs) in batches {
        if vm
            .heap
            .get_prop(ev, stop_k)
            .is_some_and(|(v, _)| v.to_bool(&vm.heap))
        {
            break;
        }
        let loc_val = match loc {
            ListenerTarget::Window => Value::Obj(global_obj),
            ListenerTarget::Document => Value::Obj(doc_obj),
            ListenerTarget::Node(nid) => wrap_node(nid, node_proto, &mut vm.heap),
        };
        vm.heap.set_prop(ev, cur_k, loc_val);
        for func in funcs {
            vm.call_callback_with_this(func, loc_val, vec![ev_val]);
            if let Some(err) = vm.last_error.take() {
                return Err(err);
            }
        }
    }
    let prevented = vm
        .heap
        .get_prop(ev, dpk)
        .is_some_and(|(v, _)| v.to_bool(&vm.heap));
    Ok(!prevented)
}

fn apply_extra_fields(vm: &mut Vm, ev: ObjId, extra: &UiEventFields) {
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

fn set_str(vm: &mut Vm, obj: ObjId, key: &str, val: &str) {
    let k = vm.heap.intern(key);
    let v = vm.heap.intern(val);
    vm.heap.set_prop(obj, k, Value::Str(v));
}

fn set_bool(vm: &mut Vm, obj: ObjId, key: &str, val: bool) {
    let k = vm.heap.intern(key);
    vm.heap.set_prop(obj, k, Value::Bool(val));
}
