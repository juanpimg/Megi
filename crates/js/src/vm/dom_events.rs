//! DOM event & structured UI event dispatch for [`super::dom_runtime::DomRuntime`].

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Document, NodeId};

use super::dom_event_fields::{apply_extra_fields, set_bool, set_str};
use super::dom_host_state::{ListenerTarget, NativeHostState};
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
        ListenerTarget::Object(obj) => Value::Obj(obj),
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
        // DOM §2.9 (#1743): Document/Window join the path only when the
        // ancestor chain actually reaches the document root; a detached
        // subtree's path ends at its topmost ancestor.
        let mut reached_document = false;
        loop {
            match guard.try_node(cur).and_then(|n| n.parent) {
                Some(parent) => {
                    if !seen.insert(parent) {
                        break;
                    }
                    if parent != guard.root() {
                        path.push(ListenerTarget::Node(parent));
                    } else {
                        reached_document = true;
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
        if reached_document {
            path.push(ListenerTarget::Document);
            path.push(ListenerTarget::Window);
        }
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
    // Real events carry an own stopImmediatePropagation (the prototype's
    // native, identity-stable); plain dispatched objects keep theirs (#2182).
    match vm.heap.get_prop(ev, sipk) {
        None => {
            vm.heap.set_prop(ev, sipk, Value::NativeFunc(1070));
        }
        Some((Value::NativeFunc(1070), _)) => {
            vm.heap.set_prop(ev, sipk, Value::NativeFunc(1070));
        }
        Some(_) => {}
    }
    let phase_k = vm.heap.intern("eventPhase");
    if vm.heap.get_prop(ev, phase_k).is_none() {
        vm.heap.set_prop(ev, phase_k, Value::Int(0));
    }
    let path = propagation_path(doc, target);
    let result = fire_phases(vm, doc, state, &path, target, ev, event_type, bubbles);
    // DOM §2.9: currentTarget/eventPhase reset once dispatch completes.
    let cur_k = vm.heap.intern("currentTarget");
    vm.heap.set_prop(ev, cur_k, Value::Null);
    vm.heap.set_prop(ev, phase_k, Value::Int(0));
    result
}

/// WHATWG DOM §2.9 invocation: capture (phase 1), at-target (phase 2),
/// bubble (phase 3). Returns `false` when default was prevented.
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
            ListenerTarget::Object(obj) => Value::Obj(obj),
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
    if let ListenerTarget::Object(obj) = target {
        vm.heap.set_prop(ev, target_k, Value::Obj(obj));
    }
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
        for entry in &batches[idx].1 {
            if (phase == 1 && !entry.capture) || (phase == 3 && entry.capture) {
                continue;
            }
            // DOM §2.9 inner invoke: a listener removed before its turn
            // (by an earlier listener in this dispatch) must not fire.
            let still_registered = {
                let st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.listeners
                    .get(&(loc, event_type.to_owned()))
                    .is_some_and(|list| list.contains(entry))
            };
            if !still_registered {
                continue;
            }
            // DOM §2.7: a `once` listener is removed before invocation, so
            // listeners it registers during its callback survive independently.
            if entry.once {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(list) = st.listeners.get_mut(&(loc, event_type.to_owned()))
                    && let Some(pos) = list.iter().position(|e| e == entry)
                {
                    list.remove(pos);
                }
            }
            let passive_k = vm.heap.intern("__megiPassive");
            vm.heap.set_prop(ev, passive_k, Value::Bool(entry.passive));
            let this_val = entry.this_obj.map_or(loc_val, Value::Obj);
            let (depth_before, regs_before, try_before) =
                (vm.frames.len(), vm.regs.len(), vm.try_stack.len());
            vm.call_callback_with_this(entry.func, this_val, vec![ev_val]);
            vm.heap.set_prop(ev, passive_k, Value::Bool(false));
            // Listener exceptions are reported, never propagated (DOM §2.9
            // report-an-exception): remaining listeners still run. A budget
            // exhaustion also restores a fresh step quota for what follows
            // (each listener invocation is its own task), and frames left
            // behind by the aborted callback are unwound.
            if let Some(err) = vm.last_error.take() {
                vm.frames.truncate(depth_before);
                vm.regs.truncate(regs_before);
                vm.try_stack.truncate(try_before);
                if matches!(err, VmError::BudgetExceeded(_)) {
                    vm.stats.steps = 0;
                }
                report_listener_error(vm, state, &err);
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
        // listeners; they never fire during capture, and never after
        // stopImmediatePropagation() from an earlier listener (#2297).
        if phase != 1
            && !vm
                .heap
                .get_prop(ev, stop_imm_k)
                .is_some_and(|(v, _)| v.to_bool(&vm.heap))
            && let Value::Obj(object) = loc_val
            && let Some(Value::Func(handler)) =
                super::dom_host_state::prop_by_name(object, &format!("on{event_type}"), &vm.heap)
        {
            let (depth_before, regs_before, try_before) =
                (vm.frames.len(), vm.regs.len(), vm.try_stack.len());
            vm.call_callback_with_this(handler, loc_val, vec![ev_val]);
            if let Some(err) = vm.last_error.take() {
                vm.frames.truncate(depth_before);
                vm.regs.truncate(regs_before);
                vm.try_stack.truncate(try_before);
                if matches!(err, VmError::BudgetExceeded(_)) {
                    vm.stats.steps = 0;
                }
                report_listener_error(vm, state, &err);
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

/// Reports a listener exception (DOM "report an exception"): appends an
/// `[error]` console-capture entry and records `last_listener_error` for
/// `JsRuntime::last_event_error()` instead of propagating to the dispatcher.
fn report_listener_error(vm: &mut Vm, state: &Arc<Mutex<NativeHostState>>, err: &VmError) {
    let units: Vec<u16> = match err {
        VmError::Thrown(Value::Obj(id)) => {
            match super::dom_host_state::prop_by_name(*id, "message", &vm.heap) {
                Some(Value::Str(sid)) => vm.heap.get_units(sid).to_vec(),
                Some(other) => other.format_units(&vm.heap),
                None => err.to_string().encode_utf16().collect(),
            }
        }
        VmError::Thrown(value) => value.format_units(&vm.heap),
        other => other.to_string().encode_utf16().collect(),
    };
    let text = String::from_utf16_lossy(&units);
    let mut entry: Vec<u16> = vec![91, 101, 114, 114, 111, 114, 93, 32];
    entry.extend_from_slice(&units);
    if vm.console_log.len() >= 4096 {
        vm.console_log.remove(0);
    }
    vm.console_log.push(entry);
    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
    st.last_listener_error = Some(text);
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
            funcs.push(super::dom_host_state::ListenerEntry::new(handler, false));
        }
        if funcs.is_empty() {
            continue;
        }
        let ev = vm.heap.alloc_object(None);
        let type_key = vm.heap.intern("type");
        let type_id = vm.heap.intern(ty);
        vm.heap.set_prop(ev, type_key, Value::Str(type_id));
        for entry in funcs {
            let this_val = entry.this_obj.map_or(wrapper, Value::Obj);
            vm.queue_callback(entry.func, this_val, vec![Value::Obj(ev)]);
            queued += 1;
        }
    }
    queued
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
