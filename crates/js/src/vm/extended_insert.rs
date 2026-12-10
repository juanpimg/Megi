//! Insertion/dialog/script-text arms of `call_extended`
//! (insertAdjacentHTML, prepend/append, before/after, lang reflection,
//! HTMLScriptElement text/noModule, dialog methods, isConnected).
//! Split from `extended` for the per-file size cap.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Attribute, Document, NodeId};

use super::Vm;
use super::dom_host_state::{NativeHostState, node_from};
use super::dom_interfaces::throw_named;
use super::extended_tree::insertion_roots;
use super::value::Value;

/// `Vm` handle to queue callbacks directly).
fn queue_dialog_event(host_state: &Arc<Mutex<NativeHostState>>, nid: NodeId, ty: &'static str) {
    host_state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .pending_dialog_events
        .push((nid, ty));
}

/// Handles insertion ids 602..=620, 633 and dialog ids 728..=731;
/// `None` means "not mine".
pub(super) fn call_extended_insert(
    id: u16,
    nid: NodeId,
    args: &[Value],
    doc_mutex: &Arc<Mutex<Document>>,
    host_state: &Arc<Mutex<NativeHostState>>,
    vm: &mut Vm,
) -> Option<Value> {
    let lock = || doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
    let heap = &mut vm.heap;
    Some(match id {
        602 => {
            // DOM §4.2.8 insertAdjacentHTML(position, text): parse the markup
            // in a detached context element, then move its children to the
            // requested position.
            let position = args
                .first()
                .map_or_else(String::new, |v| v.format(heap))
                .to_ascii_lowercase();
            let markup = args.get(1).map_or_else(String::new, |v| v.format(heap));
            {
                let mut doc = lock();
                let context = doc.create_element(megi_core::Namespace::Html, "div", Vec::new());
                let _ = megi_html::set_inner_html(&mut doc, context, &markup);
                let children: Vec<NodeId> = doc.children_ids(context).collect();
                let node = doc.try_node(nid);
                let placement = match position.as_str() {
                    "afterbegin" => Some((nid, doc.children_ids(nid).next())),
                    "beforeend" => Some((nid, None)),
                    "beforebegin" => node
                        .and_then(|n| n.parent)
                        .map(|parent| (parent, Some(nid))),
                    "afterend" => node
                        .and_then(|n| n.parent)
                        .map(|parent| (parent, doc.try_node(nid).and_then(|n| n.next_sibling))),
                    _ => None,
                };
                if let Some((parent, reference)) = placement {
                    for child in &children {
                        let _ = doc.insert_node(parent, *child, reference);
                    }
                    super::dom_upgrade::queue_connected(&doc, &children, host_state);
                }
            }
            Value::Undefined
        }
        603 | 604 => {
            // DOM §4.2.6 ChildNode/ParentNode variadic insertion: strings
            // become text nodes; prepend inserts before the first child.
            let mut doc = lock();
            let reference = if id == 603 {
                doc.children_ids(nid).next()
            } else {
                None
            };
            let mut roots = Vec::new();
            for arg in args {
                let child = match node_from(*arg, heap) {
                    Some(child) => {
                        roots.extend(insertion_roots(&doc, child));
                        child
                    }
                    None => doc.create_text_node(&arg.format(heap)),
                };
                let _ = doc.insert_node(nid, child, reference);
            }
            super::dom_upgrade::queue_connected(&doc, &roots, host_state);
            Value::Undefined
        }
        605 | 606 => {
            // DOM §4.2.6 ChildNode.before/after: insert siblings of this node.
            let mut doc = lock();
            let Some(parent) = doc.try_node(nid).and_then(|n| n.parent) else {
                return Some(Value::Undefined);
            };
            let reference = if id == 605 {
                Some(nid)
            } else {
                doc.try_node(nid).and_then(|n| n.next_sibling)
            };
            let mut roots = Vec::new();
            for arg in args {
                let child = match node_from(*arg, heap) {
                    Some(child) => {
                        roots.extend(insertion_roots(&doc, child));
                        child
                    }
                    None => doc.create_text_node(&arg.format(heap)),
                };
                let _ = doc.insert_node(parent, child, reference);
            }
            super::dom_upgrade::queue_connected(&doc, &roots, host_state);
            Value::Undefined
        }
        608 => {
            // HTMLElement.lang reflects the lang content attribute.
            let value = lock()
                .try_node(nid)
                .and_then(|n| n.as_element())
                .and_then(|e| e.get_attribute("lang"))
                .unwrap_or_default()
                .to_owned();
            Value::Str(heap.intern(&value))
        }
        609 => {
            let value = args.first().map_or_else(String::new, |v| v.format(heap));
            if let Some(element) = lock().try_node_mut(nid).and_then(|n| n.as_element_mut()) {
                if value.is_empty() {
                    element.remove_attribute("lang");
                } else {
                    element.set_attribute(Attribute::new("lang", &value), true);
                }
            }
            Value::Undefined
        }
        617 => {
            // HTMLScriptElement.text: concatenated text child data.
            let text = lock().text_content(nid);
            Value::Str(heap.intern(&text))
        }
        618 => {
            // HTMLScriptElement.text setter replaces the script's children
            // with a single text node (WHATWG HTML §4.12.1).
            let value = args.first().map_or_else(String::new, |v| v.format(heap));
            let _ = lock().set_text_content(nid, &value);
            Value::Undefined
        }
        619 => Value::Bool(
            lock()
                .try_node(nid)
                .and_then(|n| n.as_element())
                .is_some_and(|e| e.get_attribute("nomodule").is_some()),
        ),
        620 => {
            let present = args.first().is_some_and(|v| v.to_bool(heap));
            if let Some(element) = lock().try_node_mut(nid).and_then(|n| n.as_element_mut()) {
                if present {
                    element.set_attribute(Attribute::new("nomodule", ""), true);
                } else {
                    element.remove_attribute("nomodule");
                }
            }
            Value::Undefined
        }
        633 => Value::Bool(super::dom_upgrade::is_connected(&lock(), nid)),
        728 | 729 => {
            // HTMLDialogElement.show()/showModal() (HTML §4.14.4): reveal by
            // setting `open`; showModal additionally records modal state so
            // the render pipeline paints ::backdrop and top-layer order.
            // Showing an already-open dialog throws InvalidStateError.
            let was_open = {
                let guard = lock();
                guard
                    .try_node(nid)
                    .and_then(|n| n.as_element())
                    .is_some_and(|e| e.get_attribute("open").is_some())
            };
            if was_open {
                return Some(throw_named(
                    vm,
                    "InvalidStateError",
                    "The dialog is already open.",
                ));
            }
            {
                let mut guard = lock();
                if let Some(element) = guard.try_node_mut(nid).and_then(|n| n.as_element_mut()) {
                    element.set_attribute(Attribute::new("open", ""), true);
                    if id == 729 {
                        element.set_attribute(Attribute::new("data-megi-modal", ""), true);
                    }
                }
            }
            queue_dialog_event(host_state, nid, "toggle");
            Value::Undefined
        }
        730 => {
            // HTMLDialogElement.close(returnValue): closing a dialog that
            // is not open throws InvalidStateError (§4.14.4).
            let was_open = {
                let guard = lock();
                guard
                    .try_node(nid)
                    .and_then(|n| n.as_element())
                    .is_some_and(|e| e.get_attribute("open").is_some())
            };
            if !was_open {
                return Some(throw_named(
                    vm,
                    "InvalidStateError",
                    "The dialog is not open.",
                ));
            }
            let return_value = args.first().map_or_else(String::new, |v| v.format(heap));
            {
                let mut guard = lock();
                if let Some(element) = guard.try_node_mut(nid).and_then(|n| n.as_element_mut()) {
                    element.remove_attribute("open");
                    element.remove_attribute("data-megi-modal");
                    element.set_attribute(
                        Attribute::new("data-megi-return-value", &return_value),
                        true,
                    );
                }
            }
            queue_dialog_event(host_state, nid, "toggle");
            queue_dialog_event(host_state, nid, "close");
            Value::Undefined
        }
        731 => {
            let value = lock()
                .try_node(nid)
                .and_then(|n| n.as_element())
                .and_then(|e| e.get_attribute("data-megi-return-value"))
                .unwrap_or_default()
                .to_owned();
            Value::Str(heap.intern(&value))
        }
        _ => return None,
    })
}
