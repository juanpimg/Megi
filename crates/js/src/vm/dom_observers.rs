//! `MutationObserver` for the native VM (WHATWG DOM §4.4.1).
//!
//! Mutations in this VM go straight to `megi_core::Document` from many call
//! sites, so instead of recording at each one, registrations keep a snapshot
//! of the observed surface (attributes, child lists, character data) and the
//! microtask checkpoint diffs it — the same delivery timing the spec's
//! "notify mutation observers" microtask uses. Value-equal rewrites produce
//! no record, which also keeps self-triggering callbacks terminating.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Document, NodeId};

use super::Vm;
use super::dom_host_state::{NativeHostState, node_from, prop_by_name};
use super::dom_interfaces::{throw_named, wrap_node_in};
use super::value::{FuncId, ObjId, Value};

/// One `observe()` registration with its last-delivered snapshot.
pub(crate) struct MutationRegistration {
    pub observer: ObjId,
    pub callback: FuncId,
    pub target: NodeId,
    pub attributes: bool,
    pub child_list: bool,
    pub subtree: bool,
    pub character_data: bool,
    pub attribute_filter: Vec<String>,
    pub attribute_old_value: bool,
    pub character_data_old_value: bool,
    pub attrs_snapshot: HashMap<NodeId, Vec<(String, String)>>,
    pub children_snapshot: HashMap<NodeId, Vec<NodeId>>,
    pub text_snapshot: HashMap<NodeId, String>,
}

fn scope_nodes(doc: &Document, reg: &MutationRegistration) -> Vec<NodeId> {
    let mut nodes = vec![reg.target];
    if reg.subtree {
        for descendant in doc.descendants(reg.target) {
            if descendant != reg.target && !nodes.contains(&descendant) {
                nodes.push(descendant);
            }
        }
    }
    nodes
}

fn capture_attrs(doc: &Document, node: NodeId, filter: &[String]) -> Vec<(String, String)> {
    let Some(element) = doc.try_node(node).and_then(|n| n.as_element()) else {
        return Vec::new();
    };
    let mut attrs: Vec<(String, String)> = element
        .attributes
        .iter()
        .filter(|attr| filter.is_empty() || filter.iter().any(|f| f == &attr.local_name))
        .map(|attr| (attr.local_name.clone(), attr.value.clone()))
        .collect();
    attrs.sort();
    attrs
}

fn make_record(
    vm: &mut Vm,
    doc: &Document,
    node_proto: ObjId,
    target: NodeId,
    ty: &str,
    props: &[(&str, Value)],
) -> Value {
    let record = vm.heap.alloc_object(None);
    let type_key = vm.heap.intern("type");
    let type_val = vm.heap.intern(ty);
    vm.heap.set_prop(record, type_key, Value::Str(type_val));
    let target_val = wrap_node_in(doc, target, node_proto, &mut vm.heap);
    let target_key = vm.heap.intern("target");
    vm.heap.set_prop(record, target_key, target_val);
    for (name, value) in props {
        let key = vm.heap.intern(name);
        vm.heap.set_prop(record, key, *value);
    }
    Value::Obj(record)
}

fn poll_registration(
    vm: &mut Vm,
    doc: &Document,
    node_proto: ObjId,
    reg: &mut MutationRegistration,
) -> Vec<Value> {
    let mut records = Vec::new();
    let scope = scope_nodes(doc, reg);
    let scope_set: HashSet<NodeId> = scope.iter().copied().collect();

    if reg.attributes {
        for &node in &scope {
            let current = capture_attrs(doc, node, &reg.attribute_filter);
            if let Some(previous) = reg.attrs_snapshot.get(&node) {
                let previous = previous.clone();
                for (name, value) in &current {
                    let old = previous
                        .iter()
                        .find(|(n, _)| n == name)
                        .map(|(_, v)| v.clone());
                    if old.as_ref() != Some(value) {
                        let name_id = vm.heap.intern(name);
                        let old_val = if reg.attribute_old_value {
                            old.map_or(Value::Null, |v| {
                                let id = vm.heap.intern(&v);
                                Value::Str(id)
                            })
                        } else {
                            Value::Null
                        };
                        records.push(make_record(
                            vm,
                            doc,
                            node_proto,
                            node,
                            "attributes",
                            &[
                                ("attributeName", Value::Str(name_id)),
                                ("oldValue", old_val),
                            ],
                        ));
                    }
                }
                for (name, old) in &previous {
                    if !current.iter().any(|(n, _)| n == name) {
                        let name_id = vm.heap.intern(name);
                        let old_val = if reg.attribute_old_value {
                            Value::Str(vm.heap.intern(old))
                        } else {
                            Value::Null
                        };
                        records.push(make_record(
                            vm,
                            doc,
                            node_proto,
                            node,
                            "attributes",
                            &[
                                ("attributeName", Value::Str(name_id)),
                                ("oldValue", old_val),
                            ],
                        ));
                    }
                }
            }
            reg.attrs_snapshot.insert(node, current);
        }
        reg.attrs_snapshot
            .retain(|node, _| scope_set.contains(node));
    }

    if reg.child_list {
        for &node in &scope {
            let current: Vec<NodeId> = doc.children_ids(node).collect();
            if let Some(previous) = reg.children_snapshot.get(&node) {
                let previous = previous.clone();
                let added: Vec<NodeId> = current
                    .iter()
                    .copied()
                    .filter(|child| !previous.contains(child))
                    .collect();
                let removed: Vec<NodeId> = previous
                    .iter()
                    .copied()
                    .filter(|child| !current.contains(child))
                    .collect();
                if !added.is_empty() || !removed.is_empty() {
                    let wrap_all = |vm: &mut Vm, nodes: &[NodeId]| {
                        let wrapped: Vec<Value> = nodes
                            .iter()
                            .map(|&child| wrap_node_in(doc, child, node_proto, &mut vm.heap))
                            .collect();
                        let array = vm.heap.alloc_array(wrapped);
                        Value::Obj(array)
                    };
                    let added_val = wrap_all(vm, &added);
                    let removed_val = wrap_all(vm, &removed);
                    // Sibling anchors of the first change (DOM §4.4.1):
                    // added nodes anchor in the current list, removals in
                    // the previous snapshot.
                    let prev_sib = added
                        .first()
                        .and_then(|first| current.iter().position(|c| c == first))
                        .and_then(|i| if i > 0 { current.get(i - 1) } else { None })
                        .or_else(|| {
                            removed
                                .first()
                                .and_then(|first| previous.iter().position(|c| c == first))
                                .and_then(|i| if i > 0 { previous.get(i - 1) } else { None })
                        });
                    let next_sib = added
                        .last()
                        .and_then(|last| current.iter().position(|c| c == last))
                        .and_then(|i| current.get(i + 1))
                        .or_else(|| {
                            removed
                                .last()
                                .and_then(|last| previous.iter().position(|c| c == last))
                                .and_then(|i| previous.get(i + 1))
                        });
                    let wrap_opt = |vm: &mut Vm, nid: Option<&NodeId>| {
                        nid.map_or(Value::Null, |n| {
                            wrap_node_in(doc, *n, node_proto, &mut vm.heap)
                        })
                    };
                    let prev_val = wrap_opt(vm, prev_sib);
                    let next_val = wrap_opt(vm, next_sib);
                    records.push(make_record(
                        vm,
                        doc,
                        node_proto,
                        node,
                        "childList",
                        &[
                            ("addedNodes", added_val),
                            ("removedNodes", removed_val),
                            ("previousSibling", prev_val),
                            ("nextSibling", next_val),
                        ],
                    ));
                }
            }
            reg.children_snapshot.insert(node, current);
        }
        reg.children_snapshot
            .retain(|node, _| scope_set.contains(node));
    }

    if reg.character_data {
        for &node in &scope {
            let is_text = matches!(
                doc.try_node(node).map(|n| &n.kind),
                Some(
                    megi_core::NodeKind::Text(_)
                        | megi_core::NodeKind::Comment(_)
                        | megi_core::NodeKind::ProcessingInstruction { .. }
                )
            );
            if !is_text {
                continue;
            }
            let current = doc.text_content(node);
            if let Some(previous) = reg.text_snapshot.get(&node)
                && *previous != current
            {
                let old_val = if reg.character_data_old_value {
                    Value::Str(vm.heap.intern(previous))
                } else {
                    Value::Null
                };
                records.push(make_record(
                    vm,
                    doc,
                    node_proto,
                    node,
                    "characterData",
                    &[("oldValue", old_val)],
                ));
            }
            reg.text_snapshot.insert(node, current);
        }
        reg.text_snapshot.retain(|node, _| scope_set.contains(node));
    }

    records
}

/// Handles native ids `614..=616` (`observe`/`disconnect`/`takeRecords`).
pub(super) fn handle_observer_method(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    vm: &mut Vm,
) -> Value {
    let Value::Obj(observer) = this_val else {
        return Value::Undefined;
    };
    match id {
        614 => {
            // observe(target, options)
            let Some(target) = args.first().and_then(|v| node_from(*v, &vm.heap)) else {
                throw_named(
                    vm,
                    "TypeError",
                    "MutationObserver.observe: parameter 1 is not of type 'Node'",
                );
                return Value::Undefined;
            };
            let opts = args.get(1).copied();
            let opt_bool = |name: &str| -> Option<bool> {
                let Value::Obj(obj) = opts? else {
                    return None;
                };
                prop_by_name(obj, name, &vm.heap).map(|v| v.to_bool(&vm.heap))
            };
            let attribute_filter: Vec<String> = match opts {
                Some(Value::Obj(obj)) => prop_by_name(obj, "attributeFilter", &vm.heap)
                    .and_then(|v| match v {
                        Value::Obj(array) => vm.heap.array_elements(array),
                        _ => None,
                    })
                    .map_or_else(Vec::new, |els| {
                        els.iter().map(|v| v.format(&vm.heap)).collect()
                    }),
                _ => Vec::new(),
            };
            let attributes = opt_bool("attributes").unwrap_or_else(|| {
                !attribute_filter.is_empty() || opt_bool("attributeOldValue").unwrap_or(false)
            });
            let child_list = opt_bool("childList").unwrap_or(false);
            let character_data = opt_bool("characterData").unwrap_or(false);
            if !attributes && !child_list && !character_data {
                throw_named(
                    vm,
                    "TypeError",
                    "MutationObserver.observe: An invalid/not suppported type of options specified",
                );
                return Value::Undefined;
            }
            let callback = state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .mutation_callbacks
                .get(&observer)
                .copied();
            let Some(callback) = callback else {
                return Value::Undefined;
            };
            let subtree = opt_bool("subtree").unwrap_or(false);
            let mut reg = MutationRegistration {
                observer,
                callback,
                target,
                attributes,
                child_list,
                subtree,
                character_data,
                attribute_filter,
                attribute_old_value: opt_bool("attributeOldValue").unwrap_or(false),
                character_data_old_value: opt_bool("characterDataOldValue").unwrap_or(false),
                attrs_snapshot: HashMap::new(),
                children_snapshot: HashMap::new(),
                text_snapshot: HashMap::new(),
            };
            {
                let document = doc.lock().unwrap_or_else(PoisonError::into_inner);
                let scope = scope_nodes(&document, &reg);
                for node in scope {
                    if attributes {
                        let attrs = capture_attrs(&document, node, &reg.attribute_filter);
                        reg.attrs_snapshot.insert(node, attrs);
                    }
                    if child_list {
                        let children: Vec<NodeId> = document.children_ids(node).collect();
                        reg.children_snapshot.insert(node, children);
                    }
                    if character_data {
                        let text = document.text_content(node);
                        reg.text_snapshot.insert(node, text);
                    }
                }
            }
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            st.mutation_registrations
                .retain(|existing| !(existing.observer == observer && existing.target == target));
            st.mutation_registrations.push(reg);
            Value::Undefined
        }
        615 => {
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            st.mutation_registrations.retain(|r| r.observer != observer);
            // The callback stays registered: disconnect() drops
            // registrations, and re-observe() must find it again.
            Value::Undefined
        }
        616 => {
            // takeRecords(): poll this observer synchronously and hand back
            // the records instead of queueing a callback delivery.
            let node_proto = state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .node_proto;
            let mut regs = {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                std::mem::take(&mut st.mutation_registrations)
            };
            let mut records: Vec<Value> = Vec::new();
            {
                let document = doc.lock().unwrap_or_else(PoisonError::into_inner);
                for reg in regs.iter_mut() {
                    if reg.observer == observer {
                        records.extend(poll_registration(vm, &document, node_proto, reg));
                    }
                }
            }
            {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                let mut restored = std::mem::take(&mut st.mutation_registrations);
                restored.append(&mut regs);
                st.mutation_registrations = restored;
            }
            let array = vm.heap.alloc_array(records);
            Value::Obj(array)
        }
        _ => Value::Undefined,
    }
}

/// Polls every registration; queues one callback per observer with records.
/// Returns how many observer callbacks were queued (0 = fully settled).
pub(super) fn poll_and_queue(
    vm: &mut Vm,
    doc: &Arc<Mutex<Document>>,
    state: &Arc<Mutex<NativeHostState>>,
) -> usize {
    let mut regs = {
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut st.mutation_registrations)
    };
    let node_proto = state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .node_proto;
    let deliveries: Vec<(ObjId, FuncId, Vec<Value>)> = {
        let document = doc.lock().unwrap_or_else(PoisonError::into_inner);
        let mut by_observer: Vec<(ObjId, FuncId, Vec<Value>)> = Vec::new();
        for reg in regs.iter_mut() {
            let records = poll_registration(vm, &document, node_proto, reg);
            if records.is_empty() {
                continue;
            }
            if let Some(entry) = by_observer.iter_mut().find(|(o, _, _)| *o == reg.observer) {
                entry.2.extend(records);
            } else {
                by_observer.push((reg.observer, reg.callback, records));
            }
        }
        by_observer
    };
    {
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        // Registrations added while polling (none expected synchronously)
        // keep their place ahead of the restored ones.
        let mut restored = std::mem::take(&mut st.mutation_registrations);
        restored.append(&mut regs);
        st.mutation_registrations = restored;
    }
    let queued = deliveries.len();
    for (observer, callback, records) in deliveries {
        let array = vm.heap.alloc_array(records);
        vm.queue_callback(
            callback,
            Value::Obj(observer),
            vec![Value::Obj(array), Value::Obj(observer)],
        );
    }
    queued
}
