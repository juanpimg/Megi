//! DOM event & structured UI event dispatch for [`super::dom_runtime::DomRuntime`].

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Document, NodeId};

use super::dom_event_fields::{apply_extra_fields, set_bool, set_str};
use super::dom_host_state::{ListenerTarget, NativeHostState, prop_by_name};
use super::dom_interfaces::wrap_node_in;
use super::heap::Heap;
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
    let path = propagation_path(doc, target);
    let (global_obj, doc_obj, node_proto) = {
        let st = state.lock().unwrap_or_else(PoisonError::into_inner);
        (st.global_obj, st.doc_obj, st.node_proto)
    };

    // The event object carries the interface prototype for its kind so
    // `e instanceof KeyboardEvent` (etc.) holds in listeners.
    let ev_proto_name = match extra {
        UiEventFields::Keyboard { .. } => "KeyboardEvent",
        UiEventFields::Input { .. } => "InputEvent",
        UiEventFields::Focus => "FocusEvent",
        UiEventFields::Composition { .. } => "CompositionEvent",
        UiEventFields::Animation { .. } => "AnimationEvent",
        UiEventFields::Transition { .. } => "TransitionEvent",
        UiEventFields::Simple
            if matches!(
                event_type,
                "click"
                    | "dblclick"
                    | "mousedown"
                    | "mouseup"
                    | "mousemove"
                    | "mouseover"
                    | "mouseout"
                    | "mouseenter"
                    | "mouseleave"
                    | "contextmenu"
            ) =>
        {
            "MouseEvent"
        }
        UiEventFields::Simple => "Event",
    };
    let ev_proto = super::dom_interfaces::proto_on(
        &mut vm.heap,
        node_proto,
        &format!("__megiProto{ev_proto_name}"),
    );
    let ev = vm.heap.alloc_object(ev_proto);
    let target_val = match target {
        ListenerTarget::Window => Value::Obj(global_obj),
        ListenerTarget::Document => Value::Obj(doc_obj),
        ListenerTarget::Node(nid) => {
            let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
            wrap_node_in(&guard, nid, node_proto, &mut vm.heap)
        }
    };
    set_str(vm, ev, "type", event_type);
    set_bool(vm, ev, "bubbles", bubbles);
    set_bool(vm, ev, "cancelable", cancelable);
    set_bool(vm, ev, "defaultPrevented", false);
    let phase_k = vm.heap.intern("eventPhase");
    vm.heap.set_prop(ev, phase_k, Value::Int(0));
    let tk = vm.heap.intern("target");
    vm.heap.set_prop(ev, tk, target_val);
    let pdk = vm.heap.intern("preventDefault");
    vm.heap.set_prop(ev, pdk, Value::NativeFunc(431));
    let spk = vm.heap.intern("stopPropagation");
    vm.heap.set_prop(ev, spk, Value::NativeFunc(432));
    let sipk = vm.heap.intern("stopImmediatePropagation");
    vm.heap.set_prop(ev, sipk, Value::NativeFunc(1070));
    apply_extra_fields(vm, ev, extra);
    fire_phases(vm, doc, state, &path, target, ev, event_type, bubbles)
}

/// The full propagation path for `target` (WHATWG DOM §2.9): target first,
/// then ancestors (crossing shadow roots to their hosts), Document, Window.
fn propagation_path(doc: &Arc<Mutex<Document>>, target: ListenerTarget) -> Vec<ListenerTarget> {
    let mut path = vec![target];
    if let ListenerTarget::Node(mut cur) = target {
        let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
        // A corrupted parent/shadow-host cycle (#2149) must terminate:
        // each node enters the path at most once.
        let mut seen: std::collections::HashSet<NodeId> = std::collections::HashSet::new();
        seen.insert(cur);
        loop {
            match guard.try_node(cur).and_then(|n| n.parent) {
                Some(parent) => {
                    if !seen.insert(parent) {
                        break;
                    }
                    if parent != guard.root() {
                        path.push(ListenerTarget::Node(parent));
                    }
                    cur = parent;
                }
                None => match guard.shadow_host(cur) {
                    Some(host) => {
                        if !seen.insert(host) {
                            break;
                        }
                        path.push(ListenerTarget::Node(host));
                        cur = host;
                    }
                    None => break,
                },
            }
        }
        path.push(ListenerTarget::Document);
        path.push(ListenerTarget::Window);
    } else if target == ListenerTarget::Document {
        path.push(ListenerTarget::Window);
    }
    path
}

/// Dispatches an existing (JS-created) event object at `target` through the
/// same capture/target/bubble phases as internally generated events.
pub(super) fn dispatch_existing_event(
    vm: &mut Vm,
    doc: &Arc<Mutex<Document>>,
    state: &Arc<Mutex<NativeHostState>>,
    target: ListenerTarget,
    ev: ObjId,
    event_type: &str,
    bubbles: bool,
) -> Result<bool, VmError> {
    let sipk = vm.heap.intern("stopImmediatePropagation");
    if vm.heap.get_prop(ev, sipk).is_none() {
        vm.heap.set_prop(ev, sipk, Value::NativeFunc(1070));
    }
    let phase_k = vm.heap.intern("eventPhase");
    if vm.heap.get_prop(ev, phase_k).is_none() {
        vm.heap.set_prop(ev, phase_k, Value::Int(0));
    }
    let path = propagation_path(doc, target);
    fire_phases(vm, doc, state, &path, target, ev, event_type, bubbles)
}

/// WHATWG DOM §2.9 invocation: capture phase (window down to the target's
/// parent, capture listeners only, eventPhase 1), at-target (all listeners
/// in registration order, phase 2), then the bubble phase (phase 3) for
/// bubbling events. Returns `false` when default was prevented.
#[allow(clippy::too_many_arguments)]
fn fire_phases(
    vm: &mut Vm,
    doc: &Arc<Mutex<Document>>,
    state: &Arc<Mutex<NativeHostState>>,
    path: &[ListenerTarget],
    target: ListenerTarget,
    ev: ObjId,
    event_type: &str,
    bubbles: bool,
) -> Result<bool, VmError> {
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
    let ev_val = Value::Obj(ev);
    // Composed path (DOM §3.2): wrappers in propagation order, stashed so
    // Event.composedPath() can clone it during dispatch; cleared after.
    let loc_vals: Vec<Value> = path
        .iter()
        .map(|&loc| match loc {
            ListenerTarget::Window => Value::Obj(global_obj),
            ListenerTarget::Document => Value::Obj(doc_obj),
            ListenerTarget::Node(nid) => {
                let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
                wrap_node_in(&guard, nid, node_proto, &mut vm.heap)
            }
        })
        .collect();
    let path_k = vm.heap.intern("__megiPath");
    let path_arr = vm.heap.alloc_array(loc_vals.clone());
    vm.heap.set_prop(ev, path_k, Value::Obj(path_arr));
    let cur_k = vm.heap.intern("currentTarget");
    let target_k = vm.heap.intern("target");
    let stop_k = vm.heap.intern("__stopped");
    let stop_imm_k = vm.heap.intern("__stoppedImmediate");
    let dpk = vm.heap.intern("defaultPrevented");
    let phase_k = vm.heap.intern("eventPhase");
    let target_node = match target {
        ListenerTarget::Node(nid) => Some(nid),
        _ => None,
    };
    let stopped = |vm: &Vm, heap: &Heap| {
        vm.heap
            .get_prop(ev, stop_k)
            .is_some_and(|(v, _)| v.to_bool(heap))
    };
    // (path index, eventPhase) in invocation order.
    let mut sequence: Vec<(usize, i32)> = Vec::new();
    for idx in (1..path.len()).rev() {
        sequence.push((idx, 1));
    }
    sequence.push((0, 2));
    if bubbles {
        for idx in 1..path.len() {
            sequence.push((idx, 3));
        }
    }
    for (idx, phase) in sequence {
        if stopped(vm, &vm.heap) {
            break;
        }
        let loc = path[idx];
        let loc_val = loc_vals[idx];
        // WHATWG DOM §2.9: every listener sees `target` retargeted against
        // itself, so code outside a shadow tree only sees its host.
        if let Some(target_node) = target_node {
            let retargeted = {
                let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
                match loc {
                    ListenerTarget::Node(nid) => guard.retarget(nid, target_node),
                    _ => guard.retarget(guard.root(), target_node),
                }
            };
            let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
            let target_val = wrap_node_in(&guard, retargeted, node_proto, &mut vm.heap);
            vm.heap.set_prop(ev, target_k, target_val);
        }
        vm.heap.set_prop(ev, cur_k, loc_val);
        vm.heap.set_prop(ev, phase_k, Value::Int(phase));
        for (func, capture) in &batches[idx].1 {
            if (phase == 1 && !capture) || (phase == 3 && *capture) {
                continue;
            }
            vm.call_callback_with_this(*func, loc_val, vec![ev_val]);
            if let Some(err) = vm.last_error.take() {
                return Err(err);
            }
            if vm
                .heap
                .get_prop(ev, stop_imm_k)
                .is_some_and(|(v, _)| v.to_bool(&vm.heap))
            {
                break;
            }
        }
        // IDL event handler attributes (onclick, ...) are bubble-phase
        // listeners; they never fire during capture.
        if phase != 1
            && let Value::Obj(object) = loc_val
            && let Some(Value::Func(handler)) =
                super::dom_host_state::prop_by_name(object, &format!("on{event_type}"), &vm.heap)
        {
            vm.call_callback_with_this(handler, loc_val, vec![ev_val]);
            if let Some(err) = vm.last_error.take() {
                return Err(err);
            }
        }
    }
    vm.heap.set_prop(ev, phase_k, Value::Int(0));
    vm.heap.set_prop(ev, cur_k, Value::Null);
    vm.heap.delete_prop(ev, path_k);
    let prevented = vm
        .heap
        .get_prop(ev, dpk)
        .is_some_and(|(v, _)| v.to_bool(&vm.heap));
    Ok(!prevented)
}

pub(super) fn drain_dialog_events(
    vm: &mut Vm,
    doc: &Arc<Mutex<Document>>,
    state: &Arc<Mutex<NativeHostState>>,
) -> usize {
    let events = {
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut st.pending_dialog_events)
    };
    if events.is_empty() {
        return 0;
    }
    let (node_proto, doc_obj) = {
        let st = state.lock().unwrap_or_else(PoisonError::into_inner);
        (st.node_proto, st.doc_obj)
    };
    let _ = doc_obj;
    let mut queued = 0_usize;
    for (nid, ty) in events {
        let wrapper = {
            let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
            wrap_node_in(&guard, nid, node_proto, &mut vm.heap)
        };
        let mut funcs = state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .listeners
            .get(&(ListenerTarget::Node(nid), ty.to_owned()))
            .cloned()
            .unwrap_or_default();
        if let Value::Obj(object) = wrapper
            && let Some(Value::Func(handler)) =
                super::dom_host_state::prop_by_name(object, &format!("on{ty}"), &vm.heap)
        {
            funcs.push((handler, false));
        }
        if funcs.is_empty() {
            continue;
        }
        let ev = vm.heap.alloc_object(None);
        let type_key = vm.heap.intern("type");
        let type_id = vm.heap.intern(ty);
        vm.heap.set_prop(ev, type_key, Value::Str(type_id));
        for (func, _) in funcs {
            vm.queue_callback(func, wrapper, vec![Value::Obj(ev)]);
            queued += 1;
        }
    }
    queued
}

pub(super) fn event_constructor(vm: &mut Vm, this_val: Value, args: &[Value]) -> Value {
    let Value::Obj(obj) = this_val else {
        return Value::Undefined;
    };
    let event_type = args
        .first()
        .map_or_else(String::new, |value| value.format(&vm.heap));
    let init = match args.get(1).copied() {
        Some(Value::Obj(init)) => Some(init),
        _ => None,
    };
    let field = |heap: &mut Heap, name: &str| {
        init.and_then(|init| prop_by_name(init, name, heap))
            .unwrap_or(Value::Undefined)
    };
    let bubbles = field(&mut vm.heap, "bubbles").to_bool(&vm.heap);
    let cancelable = field(&mut vm.heap, "cancelable").to_bool(&vm.heap);
    let composed = field(&mut vm.heap, "composed").to_bool(&vm.heap);
    let type_id = vm.heap.intern(&event_type);
    for (name, value) in [
        ("type", Value::Str(type_id)),
        ("bubbles", Value::Bool(bubbles)),
        ("cancelable", Value::Bool(cancelable)),
        ("composed", Value::Bool(composed)),
        ("defaultPrevented", Value::Bool(false)),
        ("eventPhase", Value::Int(0)),
    ] {
        let key = vm.heap.intern(name);
        vm.heap.set_prop(obj, key, value);
    }
    // Subclass init fields (KeyboardEvent.key, InputEvent.data, ...):
    // copy any recognised dictionary members present on the init object.
    if let Some(init_obj) = init {
        for name in [
            "key",
            "code",
            "ctrlKey",
            "shiftKey",
            "altKey",
            "metaKey",
            "repeat",
            "data",
            "inputType",
            "relatedTarget",
            "animationName",
            "elapsedTime",
            "propertyName",
            "pseudoElement",
        ] {
            if let Some(value) = prop_by_name(init_obj, name, &vm.heap) {
                let key = vm.heap.intern(name);
                vm.heap.set_prop(obj, key, value);
            }
        }
    }
    Value::Undefined
}

pub(super) fn register_wrapper(node: NodeId, wrapper: ObjId, node_proto: ObjId, heap: &mut Heap) {
    let registry_key = heap.intern("__megiNodeWrappers");
    let registry = match heap.get_prop(node_proto, registry_key) {
        Some((Value::Obj(registry), _)) => registry,
        _ => {
            let registry = heap.alloc_object(None);
            heap.set_prop(node_proto, registry_key, Value::Obj(registry));
            registry
        }
    };
    let id_key = heap.intern(&node.get().to_string());
    heap.set_prop(registry, id_key, Value::Obj(wrapper));
    let key = heap.intern("__node");
    heap.set_prop(wrapper, key, Value::from_f64(f64::from(node.get())));
}
