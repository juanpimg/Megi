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
        let connected = {
            let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
            let node_proto = host_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .node_proto;
            let wrapper =
                super::dom_interfaces::wrap_node_in(&guard, node, node_proto, &mut vm.heap);
            is_connected(&guard, node).then_some(wrapper)
        };
        match connected {
            Some(wrapper) => {
                vm.queue_callback(constructor, wrapper, Vec::new());
                // Upgrade of a connected element enqueues connectedCallback
                // after construction (HTML §4.13.5); the reaction queue is
                // drained at the next microtask checkpoint, after the
                // constructor callback above has run.
                host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .custom_reactions
                    .push(super::dom_host_state::CustomReaction {
                        node,
                        kind: "connectedCallback",
                        args: Vec::new(),
                    });
            }
            None => {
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
                    && element.get_attribute("is").as_deref() == Some(name)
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

/// Whether `node` is in the document tree (WHATWG DOM "connected").
pub(super) fn is_connected(doc: &Document, node: NodeId) -> bool {
    let root = doc.root();
    let mut current = Some(node);
    while let Some(id) = current {
        if id == root {
            return true;
        }
        current = doc.try_node(id).and_then(|n| n.parent);
    }
    false
}

fn definition_matches(
    doc: &Document,
    node: NodeId,
    definition: &super::dom_custom_elements::CustomElementDefinition,
) -> bool {
    let Some(element) = doc.try_node(node).and_then(|n| n.as_element()) else {
        return false;
    };
    match &definition.extends {
        Some(base) => {
            element.local_name.eq_ignore_ascii_case(base)
                && element.get_attribute("is").as_deref() == Some(definition.name.as_str())
        }
        None => element.local_name.eq_ignore_ascii_case(&definition.name),
    }
}

/// Preorder (shadow-including) collection of defined custom elements under
/// `roots` — the subtrees an insertion/removal just touched.
fn collect_defined(
    doc: &Document,
    node: NodeId,
    definitions: &[super::dom_custom_elements::CustomElementDefinition],
    depth: usize,
    out: &mut Vec<NodeId>,
) {
    if depth > 4096 {
        return;
    }
    if definitions
        .iter()
        .any(|definition| definition_matches(doc, node, definition))
    {
        out.push(node);
    }
    if let Some(root) = doc.shadow_root(node) {
        collect_defined(doc, root, definitions, depth + 1, out);
    }
    let mut child = doc.try_node(node).and_then(|n| n.first_child);
    while let Some(id) = child {
        collect_defined(doc, id, definitions, depth + 1, out);
        child = doc.try_node(id).and_then(|n| n.next_sibling);
    }
}

fn queue_reactions(
    doc: &Document,
    roots: &[NodeId],
    state: &Arc<Mutex<NativeHostState>>,
    kind: &'static str,
    require_connected: bool,
) {
    let definitions = {
        let st = state.lock().unwrap_or_else(PoisonError::into_inner);
        st.custom_elements.clone()
    };
    if definitions.is_empty() {
        return;
    }
    let mut targets = Vec::new();
    for root in roots {
        if require_connected && !is_connected(doc, *root) {
            continue;
        }
        collect_defined(doc, *root, &definitions, 0, &mut targets);
    }
    if targets.is_empty() {
        return;
    }
    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
    for node in targets {
        st.custom_reactions
            .push(super::dom_host_state::CustomReaction {
                node,
                kind,
                args: Vec::new(),
            });
    }
}

/// Enqueues `connectedCallback` for defined elements in the inserted
/// subtrees that are now connected (HTML §4.13.5 insertion steps).
pub(super) fn queue_connected(
    doc: &Document,
    roots: &[NodeId],
    state: &Arc<Mutex<NativeHostState>>,
) {
    queue_reactions(doc, roots, state, "connectedCallback", true);
}

/// Enqueues `disconnectedCallback` for defined elements in subtrees being
/// removed from a connected tree. Call BEFORE detaching.
pub(super) fn queue_disconnected(
    doc: &Document,
    roots: &[NodeId],
    state: &Arc<Mutex<NativeHostState>>,
) {
    queue_reactions(doc, roots, state, "disconnectedCallback", true);
}

/// Enqueues `attributeChangedCallback` when the attribute is observed by the
/// element's definition (HTML §4.13.5).
pub(super) fn queue_attribute_changed(
    doc: &Document,
    node: NodeId,
    name: &str,
    old_value: Option<&[u16]>,
    new_value: Option<&[u16]>,
    heap: &mut super::heap::Heap,
    state: &Arc<Mutex<NativeHostState>>,
) {
    let observed = {
        let st = state.lock().unwrap_or_else(PoisonError::into_inner);
        st.custom_elements
            .iter()
            .filter(|definition| definition_matches(doc, node, definition))
            .any(|definition| definition.observed.iter().any(|o| o == name))
    };
    if !observed {
        return;
    }
    let name_id = heap.intern(name);
    let old_val = old_value.map_or(Value::Null, |units| {
        let id = heap.intern_units(units);
        Value::Str(id)
    });
    let new_val = new_value.map_or(Value::Null, |units| {
        let id = heap.intern_units(units);
        Value::Str(id)
    });
    state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .custom_reactions
        .push(super::dom_host_state::CustomReaction {
            node,
            kind: "attributeChangedCallback",
            args: vec![Value::Str(name_id), old_val, new_val],
        });
}

/// Drains queued reactions: wraps each element and queues its lifecycle
/// callback (looked up through the element prototype) on the VM. Returns
/// how many callbacks were queued (0 = queue empty).
pub(super) fn drain_reactions(
    vm: &mut Vm,
    doc: &Arc<Mutex<Document>>,
    state: &Arc<Mutex<NativeHostState>>,
) -> usize {
    let reactions = {
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut st.custom_reactions)
    };
    if reactions.is_empty() {
        return 0;
    }
    let mut queued = 0_usize;
    for reaction in reactions {
        let wrapper = {
            let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
            let node_proto = state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .node_proto;
            super::dom_interfaces::wrap_node_in(&guard, reaction.node, node_proto, &mut vm.heap)
        };
        match super::dom_custom_elements::get_property(vm, wrapper, reaction.kind) {
            Ok(Value::Func(func)) => {
                vm.queue_callback(func, wrapper, reaction.args);
                queued += 1;
            }
            Ok(_) => {}
            Err(()) => {
                // A Proxy trap routed an exception elsewhere; drop the rest
                // of this batch like `define` aborts on trap errors.
                break;
            }
        }
    }
    queued
}
