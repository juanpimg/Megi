//! Extended DOM surface: tree methods, shadow roots, slots and classList.
//!
//! Split from `dom_node_ops.rs` to stay within the per-file cap (AGENTS.md §4).

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Attribute, Document, NodeId, NodeKind};

use super::dom_host_state::{NativeHostState, install_accessor, node_from, wrap_node};
use super::dom_interfaces::wrap_node_in;
use super::dom_node_ops::wrap_opt;
use super::heap::Heap;
use super::value::{ObjId, Value};

/// Handles the ids owned by this module; `None` means "not mine".
#[allow(clippy::too_many_arguments)]
pub(super) fn call_extended(
    id: u16,
    this_val: Value,
    args: &[Value],
    node_proto: ObjId,
    doc_mutex: &Arc<Mutex<Document>>,
    host_state: &Arc<Mutex<NativeHostState>>,
    vm: &mut super::Vm,
) -> Option<Value> {
    // Document-level factories do not need a node receiver (the document
    // object is not a wrapped node in this VM).
    if let Some(value) =
        super::dom_factories::call_factory(id, this_val, args, node_proto, doc_mutex, &mut vm.heap)
    {
        return Some(value);
    }
    let nid = node_from(this_val, &vm.heap)?;
    let lock = || doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(value) = super::extended_tree::call_extended_tree(
        id,
        nid,
        args,
        node_proto,
        doc_mutex,
        host_state,
        &mut vm.heap,
    ) {
        return Some(value);
    }
    if let Some(value) =
        super::extended_insert::call_extended_insert(id, nid, args, doc_mutex, host_state, vm)
    {
        return Some(value);
    }
    let heap = &mut vm.heap;
    Some(match id {
        377 | 378 | 379 | 460 | 461 => {
            // WHATWG DOM §4.4: sibling/parent accessors, with the element-only
            // variants skipping text and comment nodes.
            let doc = lock();
            let related = doc.try_node(nid).and_then(|node| match id {
                377 => node.prev_sibling,
                378 => node.last_child,
                379 => node
                    .parent
                    .filter(|&parent| doc.try_node(parent).and_then(|n| n.as_element()).is_some()),
                460 => next_element_sibling(&doc, nid),
                _ => previous_element_sibling(&doc, nid),
            });
            drop(doc);
            wrap_opt(related, node_proto, heap)
        }
        459 => {
            let doc = lock();
            let nodes: Vec<NodeId> = doc.children(nid).collect();
            let wrapped = nodes
                .into_iter()
                .map(|node| wrap_node_in(&doc, node, node_proto, heap))
                .collect();
            Value::Obj(heap.alloc_array(wrapped))
        }
        376 => {
            // WHATWG DOM §4.4: numeric node type discriminator.
            let node_type = lock().try_node(nid).map_or(0, |node| match &node.kind {
                NodeKind::Element(_) => 1,
                NodeKind::Text(_) => 3,
                NodeKind::ProcessingInstruction { .. } => 7,
                NodeKind::Comment(_) => 8,
                NodeKind::Document => 9,
                NodeKind::DocumentFragment => 11,
                NodeKind::Doctype { .. } => 10,
            });
            Value::Int(node_type)
        }
        464 => {
            // WHATWG DOM §4.9.3: descendants matching every requested class.
            let class = args.first().map_or_else(String::new, |v| v.format(heap));
            let requested: Vec<&str> = class.split_ascii_whitespace().collect();
            let doc = lock();
            let nodes: Vec<NodeId> = doc
                .descendants(nid)
                .filter(|&candidate| {
                    doc.try_node(candidate)
                        .and_then(|n| n.as_element())
                        .is_some_and(|element| {
                            !requested.is_empty()
                                && element.get_attribute("class").is_some_and(|value| {
                                    let tokens: Vec<&str> =
                                        value.split_ascii_whitespace().collect();
                                    requested.iter().all(|wanted| tokens.contains(wanted))
                                })
                        })
                })
                .collect();
            drop(doc);
            let wrapped = nodes
                .into_iter()
                .map(|node| wrap_node(node, node_proto, heap))
                .collect();
            Value::Obj(heap.alloc_array(wrapped))
        }
        349 => {
            let tag = args.first().map_or_else(String::new, |v| v.format(heap));
            let doc = lock();
            let nodes: Vec<NodeId> = doc
                .descendants(nid)
                .filter(|&candidate| {
                    doc.try_node(candidate)
                        .and_then(|n| n.as_element())
                        .is_some_and(|element| element.local_name.eq_ignore_ascii_case(&tag))
                })
                .collect();
            drop(doc);
            let wrapped = nodes
                .into_iter()
                .map(|node| wrap_node(node, node_proto, heap))
                .collect();
            Value::Obj(heap.alloc_array(wrapped))
        }
        446 => {
            // WHATWG DOM §7.1: classList is a DOMTokenList over the class
            // attribute. The list object shares one prototype (like browsers).
            let tokens: Vec<String> = lock()
                .try_node(nid)
                .and_then(|n| n.as_element())
                .and_then(|e| e.get_attribute("class"))
                .unwrap_or_default()
                .split_whitespace()
                .map(str::to_owned)
                .collect();
            let proto = ensure_class_list_proto(heap, host_state);
            let list = heap.alloc_object(Some(proto));
            let key = heap.intern("__node");
            heap.set_prop(list, key, Value::from_f64(f64::from(nid.get())));
            let mut st = host_state.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(entry) = st.class_lists.iter_mut().find(|(id, _)| *id == list) {
                entry.1 = tokens;
            } else {
                st.class_lists.push((list, tokens));
            }
            Value::Obj(list)
        }
        447..=450 => mutate_class_list(id, this_val, args, doc_mutex, host_state, heap),
        452..=458 => {
            super::dom_shadow::handle_shadow_api(id, nid, args, node_proto, doc_mutex, heap)
        }
        692 => Value::Int(
            class_list_tokens(host_state, this_val).map_or(0, |tokens| tokens.len() as i32),
        ),
        693..=948 => {
            // WHATWG DOM §7.1: DOMTokenList item(index) getter.
            let index = (id - 693) as usize;
            class_list_tokens(host_state, this_val)
                .and_then(|tokens| tokens.get(index).cloned())
                .map_or(Value::Undefined, |token| Value::Str(heap.intern(&token)))
        }
        _ => return None,
    })
}

fn next_element_sibling(doc: &Document, node: NodeId) -> Option<NodeId> {
    let mut current = doc.try_node(node)?.next_sibling;
    while let Some(candidate) = current {
        if doc
            .try_node(candidate)
            .and_then(|n| n.as_element())
            .is_some()
        {
            return Some(candidate);
        }
        current = doc.try_node(candidate).and_then(|n| n.next_sibling);
    }
    None
}

fn previous_element_sibling(doc: &Document, node: NodeId) -> Option<NodeId> {
    let mut current = doc.try_node(node)?.prev_sibling;
    while let Some(candidate) = current {
        if doc
            .try_node(candidate)
            .and_then(|n| n.as_element())
            .is_some()
        {
            return Some(candidate);
        }
        current = doc.try_node(candidate).and_then(|n| n.prev_sibling);
    }
    None
}

fn class_list_tokens(
    host_state: &Arc<Mutex<NativeHostState>>,
    value: Value,
) -> Option<Vec<String>> {
    let Value::Obj(handle) = value else {
        return None;
    };
    let st = host_state.lock().unwrap_or_else(PoisonError::into_inner);
    st.class_lists
        .iter()
        .find(|(id, _)| *id == handle)
        .map(|(_, tokens)| tokens.clone())
}

fn ensure_class_list_proto(heap: &mut Heap, host_state: &Arc<Mutex<NativeHostState>>) -> ObjId {
    let mut st = host_state.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(proto) = st.class_list_proto {
        return proto;
    }
    let proto = heap.alloc_object(None);
    install_accessor(heap, proto, "length", Some(692), None);
    for index in 0..256 {
        install_accessor(heap, proto, &index.to_string(), Some(693 + index), None);
    }
    for (name, id) in [
        ("contains", 447_u16),
        ("add", 448),
        ("remove", 449),
        ("toggle", 450),
    ] {
        let key = heap.intern(name);
        heap.set_prop(proto, key, Value::NativeFunc(id));
    }
    st.class_list_proto = Some(proto);
    proto
}

fn mutate_class_list(
    id: u16,
    this_val: Value,
    args: &[Value],
    doc_mutex: &Arc<Mutex<Document>>,
    host_state: &Arc<Mutex<NativeHostState>>,
    heap: &mut Heap,
) -> Value {
    let Some(nid) = node_from(this_val, heap) else {
        return Value::Undefined;
    };
    let requested: Vec<String> = args.iter().map(|value| value.format(heap)).collect();
    let mut doc = doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
    let mut tokens: Vec<String> = doc
        .try_node(nid)
        .and_then(|n| n.as_element())
        .and_then(|e| e.get_attribute("class"))
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    if id == 447 {
        return Value::Bool(
            requested
                .first()
                .is_some_and(|token| tokens.contains(token)),
        );
    }
    for token in &requested {
        match id {
            448 => {
                if !tokens.contains(token) {
                    tokens.push(token.clone());
                }
            }
            449 => tokens.retain(|existing| existing != token),
            _ => {
                if let Some(position) = tokens.iter().position(|existing| existing == token) {
                    tokens.remove(position);
                } else {
                    tokens.push(token.clone());
                }
            }
        }
    }
    if let Some(element) = doc.try_node_mut(nid).and_then(|n| n.as_element_mut()) {
        element.set_attribute(Attribute::new("class", tokens.join(" ")), true);
    }
    drop(doc);
    let Value::Obj(list) = this_val else {
        return Value::Undefined;
    };
    {
        let mut st = host_state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = st.class_lists.iter_mut().find(|(id, _)| *id == list) {
            entry.1 = tokens.clone();
        } else {
            st.class_lists.push((list, tokens.clone()));
        }
    }
    if id == 450 {
        return Value::Bool(
            requested
                .first()
                .is_some_and(|token| tokens.contains(token)),
        );
    }
    Value::Undefined
}
