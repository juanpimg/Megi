//! Parent-realm proxy operations on child-frame nodes (contentDocument
//! node wrappers): attribute/text access and scoped queries forwarded to
//! the child document. Split from `dom_frame_bridge` for the size cap.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Attribute, NodeId};

use super::Vm;
use super::dom_frame_bridge::{child_doc_for, child_node_proxy, unpack};
use super::dom_host_state::{NativeHostState, prop_by_name};
use super::heap::Heap;
use super::value::Value;

fn proxy_iframe(this_val: Value, heap: &Heap) -> Option<NodeId> {
    let Value::Obj(obj) = this_val else {
        return None;
    };
    unpack(prop_by_name(obj, "__iframeNode", heap), heap)
}

pub(super) fn handle_child_proxy_op(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    vm: &mut Vm,
) -> Value {
    let Some(iframe) = proxy_iframe(this_val, &vm.heap) else {
        return Value::Undefined;
    };
    let Some(child_doc) = child_doc_for(state, iframe) else {
        return Value::Null;
    };
    let child_node_of = |heap: &Heap| -> Option<NodeId> {
        let Value::Obj(obj) = this_val else {
            return None;
        };
        unpack(prop_by_name(obj, "__childNode", heap), heap)
    };
    match id {
        652 => {
            // childNode.setAttribute(name, value)
            if let (Some(node), Some(name)) = (
                child_node_of(&vm.heap),
                args.first().map(|v| v.format(&vm.heap)),
            ) {
                let value = args.get(1).map_or_else(String::new, |v| v.format(&vm.heap));
                let mut guard = child_doc.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(el) = guard.try_node_mut(node).and_then(|n| n.as_element_mut()) {
                    el.set_attribute(Attribute::new(&name, &value), true);
                }
            }
            Value::Undefined
        }
        653 => {
            let name = args
                .first()
                .map_or_else(String::new, |v| v.format(&vm.heap));
            let value = child_node_of(&vm.heap).and_then(|node| {
                let guard = child_doc.lock().unwrap_or_else(PoisonError::into_inner);
                guard
                    .try_node(node)
                    .and_then(|n| n.as_element())
                    .and_then(|e| e.get_attribute(&name))
                    .map(str::to_owned)
            });
            value.map_or(Value::Null, |v| Value::Str(vm.heap.intern(&v)))
        }
        654 => {
            let text = child_node_of(&vm.heap).map_or_else(String::new, |node| {
                child_doc
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .text_content(node)
            });
            Value::Str(vm.heap.intern(&text))
        }
        655 => {
            if let Some(node) = child_node_of(&vm.heap) {
                let value = args
                    .first()
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                let _ = child_doc
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .set_text_content(node, &value);
            }
            Value::Undefined
        }
        656 => {
            // contentDocument.getElementById(id)
            let needle = args
                .first()
                .map_or_else(String::new, |v| v.format(&vm.heap));
            let found = {
                let guard = child_doc.lock().unwrap_or_else(PoisonError::into_inner);
                guard.get_element_by_id(&needle)
            };
            found.map_or(Value::Null, |node| {
                child_node_proxy(vm, state, iframe, node)
            })
        }
        657 | 658 => {
            // contentDocument.querySelector(All)(selector): simple #id/.class/tag
            // via the shared document query helper.
            let selector = args
                .first()
                .map_or_else(String::new, |v| v.format(&vm.heap));
            let nodes = {
                let guard = child_doc.lock().unwrap_or_else(PoisonError::into_inner);
                super::dom_host_state::query_selector(&guard, &selector)
            };
            if id == 657 {
                nodes.first().copied().map_or(Value::Null, |node| {
                    child_node_proxy(vm, state, iframe, node)
                })
            } else {
                let wrapped: Vec<Value> = nodes
                    .iter()
                    .map(|&node| child_node_proxy(vm, state, iframe, node))
                    .collect();
                Value::Obj(vm.heap.alloc_array(wrapped))
            }
        }
        659 => {
            // childNode.appendChild(childProxy)
            let Some(parent) = child_node_of(&vm.heap) else {
                return Value::Undefined;
            };
            let child_arg = args.first().copied().unwrap_or(Value::Undefined);
            let Some(child) = (match child_arg {
                Value::Obj(o) => unpack(prop_by_name(o, "__childNode", &vm.heap), &vm.heap),
                _ => None,
            }) else {
                return Value::Undefined;
            };
            let mut guard = child_doc.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = guard.insert_node(parent, child, None);
            child_arg
        }
        660 | 661 => {
            // childNode.querySelector(All)(selector) scoped to the subtree.
            let selector = args
                .first()
                .map_or_else(String::new, |v| v.format(&vm.heap));
            let Some(scope) = child_node_of(&vm.heap) else {
                return Value::Undefined;
            };
            let nodes = {
                let guard = child_doc.lock().unwrap_or_else(PoisonError::into_inner);
                super::dom_host_state::query_selector(&guard, &selector)
                    .into_iter()
                    .filter(|candidate| {
                        guard
                            .descendants(scope)
                            .any(|descendant| descendant == *candidate)
                    })
                    .collect::<Vec<_>>()
            };
            if id == 660 {
                nodes.first().copied().map_or(Value::Null, |node| {
                    child_node_proxy(vm, state, iframe, node)
                })
            } else {
                let wrapped: Vec<Value> = nodes
                    .iter()
                    .map(|&node| child_node_proxy(vm, state, iframe, node))
                    .collect();
                Value::Obj(vm.heap.alloc_array(wrapped))
            }
        }
        _ => Value::Undefined,
    }
}
