//! Shadow DOM APIs for the native VM: `attachShadow`, `shadowRoot`, slotting.
//!
//! Split from `extended.rs` (AGENTS.md §4) while porting the Boa-era
//! `gap_apis/slots.rs` behaviour onto `megi_core::Document`.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Attribute, Document, NodeId, ShadowRootMode};

use super::Vm;
use super::dom_host_state::prop_by_name;
use super::dom_interfaces::{throw_named, wrap_node_in};
use super::heap::Heap;
use super::value::{ObjId, Value};

/// Elements that may host a shadow root (WHATWG HTML §4.8.2 "valid shadow host").
const SHADOW_HOST_SAFELIST: &[&str] = &[
    "article",
    "aside",
    "blockquote",
    "body",
    "div",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "main",
    "nav",
    "p",
    "section",
    "span",
];

/// `Element.attachShadow(init)` (WHATWG DOM §4.8.2), including its exceptions.
pub(super) fn attach_shadow(
    this_val: Value,
    args: &[Value],
    node_proto: ObjId,
    doc_mutex: &Arc<Mutex<Document>>,
    vm: &mut Vm,
) -> Value {
    let Some(nid) = super::dom_host_state::node_from(this_val, &vm.heap) else {
        return throw_named(vm, "TypeError", "Illegal invocation");
    };
    let lock = || doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
    let tag = lock()
        .try_node(nid)
        .and_then(|node| node.as_element())
        .map_or_else(String::new, |element| {
            element.local_name.to_ascii_lowercase()
        });
    if !(SHADOW_HOST_SAFELIST.contains(&tag.as_str()) || tag.contains('-')) {
        return throw_named(
            vm,
            "NotSupportedError",
            "This element does not support shadow roots",
        );
    }
    let mode = match args.first().copied() {
        Some(Value::Obj(init)) => prop_by_name(init, "mode", &vm.heap)
            .map_or_else(String::new, |value| value.format(&vm.heap)),
        _ => String::new(),
    };
    let mode = match mode.as_str() {
        "open" => ShadowRootMode::Open,
        "closed" => ShadowRootMode::Closed,
        _ => return throw_named(vm, "TypeError", "mode must be \"open\" or \"closed\""),
    };
    let attached = {
        let mut doc = lock();
        if doc.shadow_root(nid).is_some() {
            None
        } else {
            doc.attach_shadow(nid, mode).ok()
        }
    };
    let Some(root) = attached else {
        return throw_named(
            vm,
            "InvalidStateError",
            "This element already hosts a shadow root",
        );
    };
    let doc = lock();
    wrap_node_in(&doc, root, node_proto, &mut vm.heap)
}

/// Dispatches `Element.shadowRoot`/`slot`/`assignedSlot` and slot operations.
pub(super) fn handle_shadow_api(
    id: u16,
    nid: NodeId,
    args: &[Value],
    node_proto: ObjId,
    doc_mutex: &Arc<Mutex<Document>>,
    heap: &mut Heap,
) -> Value {
    let lock = || doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
    match id {
        452 => {
            let doc = lock();
            let root = doc
                .shadow_root_data(nid)
                .and_then(|data| (data.mode == ShadowRootMode::Open).then_some(data.root));
            root.map_or(Value::Null, |root| {
                wrap_node_in(&doc, root, node_proto, heap)
            })
        }
        453 => {
            let slot = lock()
                .try_node(nid)
                .and_then(|node| node.as_element())
                .and_then(|element| element.get_attribute("slot"))
                .unwrap_or_default()
                .to_owned();
            Value::Str(heap.intern(&slot))
        }
        454 => {
            let value = args
                .first()
                .map_or_else(String::new, |arg| arg.format(heap));
            if let Some(element) = lock().try_node_mut(nid).and_then(|n| n.as_element_mut()) {
                if value.is_empty() {
                    element.remove_attribute("slot");
                } else {
                    element.set_attribute(Attribute::new("slot", &value), true);
                }
            }
            Value::Undefined
        }
        455 => {
            let doc = lock();
            doc.assigned_slot(nid).map_or(Value::Null, |slot| {
                wrap_node_in(&doc, slot, node_proto, heap)
            })
        }
        456 | 457 => {
            let flatten = args
                .first()
                .copied()
                .filter(|value| matches!(value, Value::Obj(_)))
                .and_then(|value| match value {
                    Value::Obj(options) => prop_by_name(options, "flatten", heap),
                    _ => None,
                })
                .is_some_and(|value| value.to_bool(heap));
            let assigned = {
                let doc = lock();
                assigned_nodes(&doc, nid, flatten)
                    .into_iter()
                    .filter(|&node| {
                        id == 456 || doc.try_node(node).and_then(|n| n.as_element()).is_some()
                    })
                    .collect::<Vec<_>>()
            };
            let doc = lock();
            let wrapped = assigned
                .into_iter()
                .map(|node| wrap_node_in(&doc, node, node_proto, heap))
                .collect();
            Value::Obj(heap.alloc_array(wrapped))
        }
        458 => {
            let nodes: Vec<NodeId> = args
                .iter()
                .filter_map(|value| super::dom_host_state::node_from(*value, heap))
                .collect();
            let _ = lock().assign_slot(nid, nodes);
            Value::Undefined
        }
        _ => Value::Undefined,
    }
}

/// WHATWG DOM §4.8.4: assigned nodes, or the flattened (distributed) nodes.
fn assigned_nodes(doc: &Document, slot: NodeId, flatten: bool) -> Vec<NodeId> {
    let direct = doc.assigned_nodes(slot);
    if !flatten {
        return direct;
    }
    // A detached slot (or one outside any shadow tree) has no fallback.
    let Some(root) = doc.tree_root(slot) else {
        return Vec::new();
    };
    if doc.shadow_host(root).is_none() {
        return Vec::new();
    }
    let seeds = if direct.is_empty() {
        doc.children(slot)
            .filter(|&node| {
                doc.try_node(node).is_some_and(|node| {
                    matches!(
                        node.kind,
                        megi_core::NodeKind::Element(_) | megi_core::NodeKind::Text(_)
                    )
                })
            })
            .collect()
    } else {
        direct
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for node in seeds {
        flatten_node(doc, node, &mut seen, &mut out);
    }
    out
}

fn flatten_node(doc: &Document, node: NodeId, seen: &mut HashSet<NodeId>, out: &mut Vec<NodeId>) {
    if !seen.insert(node) {
        return;
    }
    if doc.slot_name(node).is_none() {
        out.push(node);
        return;
    }
    let assigned = doc.assigned_nodes(node);
    if assigned.is_empty() {
        for child in doc.children(node) {
            flatten_node(doc, child, seen, out);
        }
    } else {
        for child in assigned {
            flatten_node(doc, child, seen, out);
        }
    }
}
