//! Constraint-validation subset for the native VM (HTML 4.10.21):
//! `validity`/`checkValidity`/`setCustomValidity`/`requestSubmit`
//! (split from `dom_media_api` for the per-file size cap).

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Document, NodeId};

use super::Vm;
use super::dom_host_state::{ListenerTarget, NativeHostState, node_from, prop_by_name};
use super::dom_interfaces::wrap_node_in;
use super::value::{ObjId, Value};

/// (valueMissing, customError) for a form control: `required` with an
/// empty value, or a non-empty custom-validity message set via
/// `setCustomValidity` (stored on the element wrapper).
fn validity_flags(doc: &Document, nid: NodeId, wrapper: Option<ObjId>, vm: &Vm) -> (bool, bool) {
    let value_missing = doc
        .try_node(nid)
        .and_then(|n| n.as_element())
        .is_some_and(|el| {
            el.get_attribute("required").is_some()
                && el.get_attribute("value").is_none_or(|v| v.is_empty())
        });
    let custom_error = wrapper.is_some_and(|obj| {
        matches!(
            prop_by_name(obj, "__megi_custom_validity", &vm.heap),
            Some(Value::Str(sid)) if !vm.heap.get_units(sid).is_empty()
        )
    });
    (value_missing, custom_error)
}

fn fire_invalid(
    vm: &mut Vm,
    doc: &Arc<Mutex<Document>>,
    state: &Arc<Mutex<NativeHostState>>,
    nid: NodeId,
) {
    let ev = vm.heap.alloc_object(None);
    for (name, value) in [
        ("type", Value::Str(vm.heap.intern("invalid"))),
        ("bubbles", Value::Bool(false)),
        ("cancelable", Value::Bool(true)),
        ("__megi_event", Value::Bool(true)),
        ("defaultPrevented", Value::Bool(false)),
    ] {
        let key = vm.heap.intern(name);
        vm.heap.set_prop(ev, key, value);
    }
    let _ = super::dom_events::dispatch_existing_event(
        vm,
        doc,
        state,
        ListenerTarget::Node(nid),
        ev,
        "invalid",
        false,
    );
}

/// Constraint-validation subset (HTML §4.10.21): `validity` getter (1077),
/// `checkValidity` (1078), `setCustomValidity` (1079) and form
/// `requestSubmit` (1080). Only valueMissing/customError are modeled.
pub(super) fn handle_validity(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    vm: &mut Vm,
) -> Value {
    let wrapper = match this_val {
        Value::Obj(obj) => Some(obj),
        _ => None,
    };
    let Some(nid) = wrapper.and_then(|obj| node_from(Value::Obj(obj), &vm.heap)) else {
        return if id == 1078 {
            Value::Bool(true)
        } else {
            Value::Undefined
        };
    };
    match id {
        1077 => {
            let (value_missing, custom_error) = {
                let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
                validity_flags(&guard, nid, wrapper, vm)
            };
            let obj = vm.heap.alloc_object(None);
            for (name, value) in [
                ("valueMissing", value_missing),
                ("customError", custom_error),
                ("badInput", false),
                ("patternMismatch", false),
                ("rangeOverflow", false),
                ("rangeUnderflow", false),
                ("stepMismatch", false),
                ("tooLong", false),
                ("tooShort", false),
                ("typeMismatch", false),
            ] {
                let key = vm.heap.intern(name);
                vm.heap.set_prop(obj, key, Value::Bool(value));
            }
            let valid_key = vm.heap.intern("valid");
            vm.heap
                .set_prop(obj, valid_key, Value::Bool(!value_missing && !custom_error));
            Value::Obj(obj)
        }
        1078 => {
            let valid = {
                let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
                let (vmiss, cerr) = validity_flags(&guard, nid, wrapper, vm);
                !vmiss && !cerr
            };
            if !valid {
                fire_invalid(vm, doc, state, nid);
            }
            Value::Bool(valid)
        }
        1079 => {
            if let Some(obj) = wrapper {
                let units: Vec<u16> = match args.first() {
                    Some(Value::Str(sid)) => vm.heap.get_units(*sid).to_vec(),
                    Some(other) => other.format_units(&vm.heap),
                    None => Vec::new(),
                };
                let key = vm.heap.intern("__megi_custom_validity");
                let val = vm.heap.intern_units(&units);
                vm.heap.set_prop(obj, key, Value::Str(val));
            }
            Value::Undefined
        }
        1080 => {
            // requestSubmit: validate descendant controls; invalid ones get
            // an `invalid` event and submission is blocked (returns undefined).
            let node_proto = {
                let st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.node_proto
            };
            let invalid_controls: Vec<NodeId> = {
                let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
                guard
                    .descendants(nid)
                    .filter(|&child| {
                        guard
                            .try_node(child)
                            .and_then(|n| n.as_element())
                            .is_some_and(|el| {
                                el.namespace == megi_core::Namespace::Html
                                    && matches!(
                                        el.local_name.as_str(),
                                        "input" | "select" | "textarea"
                                    )
                            })
                    })
                    .filter(|&child| {
                        let wrapped = wrap_node_in(&guard, child, node_proto, &mut vm.heap);
                        let wobj = match wrapped {
                            Value::Obj(obj) => Some(obj),
                            _ => None,
                        };
                        let (vmiss, cerr) = validity_flags(&guard, child, wobj, vm);
                        vmiss || cerr
                    })
                    .collect()
            };
            if !invalid_controls.is_empty() {
                for child in invalid_controls {
                    fire_invalid(vm, doc, state, child);
                }
                return Value::Undefined;
            }
            let ev = vm.heap.alloc_object(None);
            for (name, value) in [
                ("type", Value::Str(vm.heap.intern("submit"))),
                ("bubbles", Value::Bool(true)),
                ("cancelable", Value::Bool(true)),
                ("__megi_event", Value::Bool(true)),
                ("defaultPrevented", Value::Bool(false)),
            ] {
                let key = vm.heap.intern(name);
                vm.heap.set_prop(ev, key, value);
            }
            let _ = super::dom_events::dispatch_existing_event(
                vm,
                doc,
                state,
                ListenerTarget::Node(nid),
                ev,
                "submit",
                true,
            );
            Value::Undefined
        }
        _ => Value::Undefined,
    }
}
