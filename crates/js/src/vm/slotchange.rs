//! `slotchange` events for distributed `<slot>` elements (WHATWG DOM §4.8.4).

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Document, NodeId};

use super::Vm;
use super::dom_host_state::{ListenerTarget, NativeHostState};
use super::dom_interfaces::wrap_node_in;
use super::value::{FuncId, ObjId, Value};

/// Mutating host ids after which the shadow distribution may have changed.
pub(super) fn may_change_distribution(id: u16) -> bool {
    matches!(
        id,
        315 // innerHTML setter
            | 327 | 328 // setAttribute / removeAttribute
            | 330 | 331 // appendChild / removeChild
            | 338 | 339 // insertBefore / replaceChild
            | 343 // ChildNode.remove
            | 454 // element.slot setter
            | 458 // slot.assign
            | 313 // textContent setter
            | 602..=606 // insertAdjacentHTML / prepend / append / before / after
    )
}

/// Recomputes slot assignments and queues a `slotchange` event on every slot
/// whose assigned nodes changed since the last snapshot.
pub(super) fn queue_slotchange_events(
    vm: &mut Vm,
    doc_mutex: &Arc<Mutex<Document>>,
    host_state: &Arc<Mutex<NativeHostState>>,
    node_proto: ObjId,
) {
    let current: Vec<(NodeId, Vec<NodeId>)> = {
        let doc = doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
        if !doc.has_shadow_roots() {
            return;
        }
        let mut slots = Vec::new();
        for (_, root) in doc.shadow_root_entries() {
            for node in doc.descendants_inclusive(root) {
                if doc.slot_name(node).is_some() {
                    slots.push((node, doc.assigned_nodes(node)));
                }
            }
        }
        slots
    };
    let mut pending: Vec<(FuncId, NodeId)> = Vec::new();
    {
        let mut st = host_state.lock().unwrap_or_else(PoisonError::into_inner);
        for (slot, nodes) in current {
            let changed = {
                let previous = st.slot_snapshot.iter_mut().find(|(id, _)| *id == slot);
                match previous {
                    Some(entry) => {
                        let changed = entry.1 != nodes;
                        entry.1 = nodes;
                        changed
                    }
                    None => {
                        let changed = !nodes.is_empty();
                        st.slot_snapshot.push((slot, nodes));
                        changed
                    }
                }
            };
            if changed
                && let Some(listeners) = st
                    .listeners
                    .get(&(ListenerTarget::Node(slot), "slotchange".to_owned()))
            {
                pending.extend(listeners.iter().map(|entry| (entry.func, slot)));
            }
        }
    }
    for (func, slot) in pending {
        let slot_val = {
            let doc = doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
            wrap_node_in(&doc, slot, node_proto, &mut vm.heap)
        };
        let event = vm.heap.alloc_object(None);
        // WHATWG DOM §4.8.4: slotchange bubbles and is not cancelable.
        for (name, value) in [
            ("type", Value::Str(vm.heap.intern("slotchange"))),
            ("target", slot_val),
            ("bubbles", Value::Bool(true)),
        ] {
            let key = vm.heap.intern(name);
            vm.heap.set_prop(event, key, value);
        }
        let pd = vm.heap.intern("preventDefault");
        vm.heap.set_prop(event, pd, Value::NativeFunc(431));
        let sp = vm.heap.intern("stopPropagation");
        vm.heap.set_prop(event, sp, Value::NativeFunc(432));
        vm.queue_callback(func, slot_val, vec![Value::Obj(event)]);
    }
}
