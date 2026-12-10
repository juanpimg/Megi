//! Custom element upgrade reactions (WHATWG HTML §4.13.5).
//!
//! Split from `dom_custom_elements.rs` (AGENTS.md §4).

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Document, NodeId};

use super::Vm;
use super::dom_host_state::NativeHostState;
use super::value::Value;

/// Walks the shadow-including tree and queues construction of every matching
/// element. The constructor runs once the host native returns, so `super()`
/// inside it reaches the host again (a nested construction during the same
/// host call would find `vm.host` empty).
pub(super) fn upgrade_candidates(
    vm: &mut Vm,
    host_state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    name: &str,
    extends: Option<&str>,
    constructor: Value,
) {
    let Value::Func(constructor) = constructor else {
        return;
    };
    let candidates = {
        let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
        let mut out = Vec::new();
        collect_candidates(&guard, guard.root(), name, extends, 0, &mut out);
        out
    };
    for node in candidates {
        let wrapper = {
            let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
            let node_proto = host_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .node_proto;
            super::dom_interfaces::wrap_node_in(&guard, node, node_proto, &mut vm.heap)
        };
        vm.queue_callback(constructor, wrapper, Vec::new());
    }
}

/// Preorder walk that enters a host's shadow tree before its light children.
fn collect_candidates(
    doc: &Document,
    node: NodeId,
    name: &str,
    extends: Option<&str>,
    depth: usize,
    out: &mut Vec<NodeId>,
) {
    if depth > 4096 {
        return;
    }
    if let Some(element) = doc.try_node(node).and_then(|n| n.as_element()) {
        let matches = match extends {
            Some(ext) => {
                element.local_name.eq_ignore_ascii_case(ext)
                    && element.get_attribute("is") == Some(name)
            }
            None => element.local_name == name,
        };
        if matches {
            out.push(node);
        }
    }
    if let Some(root) = doc.shadow_root(node) {
        collect_candidates(doc, root, name, extends, depth + 1, out);
    }
    let mut child = doc.try_node(node).and_then(|n| n.first_child);
    while let Some(id) = child {
        collect_candidates(doc, id, name, extends, depth + 1, out);
        child = doc.try_node(id).and_then(|n| n.next_sibling);
    }
}
