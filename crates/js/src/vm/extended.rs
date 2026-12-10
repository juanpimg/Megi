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

/// Full selector match used by `matches`/`closest`/`querySelector`.
/// Delegates to the `megi-css` selector engine when available (the native-vm
/// build), which handles compound selectors (`.a.b`, `div.item`), combinators
/// and pseudo-classes; without the dependency it falls back to the simple
/// tag/`#id`/`.class` matcher below.
fn selector_matches(doc: &Document, node: NodeId, selector: &str) -> bool {
    #[cfg(feature = "native-vm")]
    {
        megi_css::query::matches(doc, node, selector)
    }
    #[cfg(not(feature = "native-vm"))]
    {
        let _ = (doc, node);
        simple_matches(doc, node, selector)
    }
}

/// Selector match for `matches`/`closest`/`querySelector` (element scope).
fn node_matches(doc: &Document, node: NodeId, selector: &str) -> bool {
    let selector = selector.trim();
    // CSS Scoping §3.4: `::slotted(<compound>)` matches a slotable assigned to
    // a slot. An optional compound before it constrains that slot
    // (`.named::slotted(span)`).
    if let Some(open) = selector.find("::slotted(") {
        if !selector.ends_with(')') {
            return false;
        }
        let slot_selector = selector[..open].trim();
        let inner = &selector[open + "::slotted(".len()..selector.len() - 1];
        let Some(slot) = doc.assigned_slot(node) else {
            return false;
        };
        return (slot_selector.is_empty() || selector_matches(doc, slot, slot_selector))
            && selector_matches(doc, node, inner.trim());
    }
    selector_matches(doc, node, selector)
}

/// Matches a single tag, `#id` or `.class` compound. Fallback for builds
/// without the `megi-css` selector engine.
#[cfg(not(feature = "native-vm"))]
fn simple_matches(doc: &Document, node: NodeId, selector: &str) -> bool {
    let Some(element) = doc.try_node(node).and_then(|n| n.as_element()) else {
        return false;
    };
    if let Some(id) = selector.strip_prefix('#') {
        element.get_attribute("id") == Some(id)
    } else if let Some(class) = selector.strip_prefix('.') {
        element
            .get_attribute("class")
            .is_some_and(|value| value.split_whitespace().any(|token| token == class))
    } else if let Some(inner) = selector
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    {
        // CSS Selectors §6.3: `[attr]` and `[attr=value]`.
        match inner.split_once('=') {
            Some((name, value)) => {
                let name = name.trim();
                let value = value.trim().trim_matches('"').trim_matches('\'');
                element.get_attribute(name) == Some(value)
            }
            None => element.get_attribute(inner.trim()).is_some(),
        }
    } else {
        element.local_name.eq_ignore_ascii_case(selector)
    }
}

/// The node ids an insertion of `cid` actually moves: a fragment's children,
/// otherwise the node itself.
fn insertion_roots(doc: &Document, cid: NodeId) -> Vec<NodeId> {
    if matches!(
        doc.try_node(cid).map(|n| &n.kind),
        Some(megi_core::NodeKind::DocumentFragment)
    ) {
        doc.children_ids(cid).collect()
    } else {
        vec![cid]
    }
}

/// Queues a `toggle`/`close` notification for a dialog method call; the
/// microtask checkpoint turns these into listener calls (this layer has no
/// `Vm` handle to queue callbacks directly).
fn queue_dialog_event(host_state: &Arc<Mutex<NativeHostState>>, nid: NodeId, ty: &'static str) {
    host_state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .pending_dialog_events
        .push((nid, ty));
}

/// True when `descendant` is `ancestor` or one of its descendants.
fn is_inclusive_ancestor(doc: &Document, ancestor: NodeId, descendant: NodeId) -> bool {
    let mut current = Some(descendant);
    while let Some(candidate) = current {
        if candidate == ancestor {
            return true;
        }
        current = doc.try_node(candidate).and_then(|n| n.parent);
    }
    false
}

/// Handles the ids owned by this module; `None` means "not mine".
#[allow(clippy::too_many_arguments)]
pub(super) fn call_extended(
    id: u16,
    this_val: Value,
    args: &[Value],
    node_proto: ObjId,
    doc_mutex: &Arc<Mutex<Document>>,
    host_state: &Arc<Mutex<NativeHostState>>,
    heap: &mut Heap,
) -> Option<Value> {
    // Document-level factories do not need a node receiver (the document
    // object is not a wrapped node in this VM).
    if let Some(value) =
        super::dom_factories::call_factory(id, this_val, args, node_proto, doc_mutex, heap)
    {
        return Some(value);
    }
    let nid = node_from(this_val, heap)?;
    let lock = || doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
    Some(match id {
        338 => {
            // WHATWG DOM §4.2.3: insertBefore(node, child) returns the inserted node.
            let Some(new_node) = args.first().and_then(|v| node_from(*v, heap)) else {
                return Some(Value::Undefined);
            };
            let reference = args.get(1).and_then(|v| node_from(*v, heap));
            let roots = insertion_roots(&lock(), new_node);
            let inserted = lock()
                .insert_before_child(nid, new_node, reference)
                .unwrap_or(new_node);
            super::dom_upgrade::queue_connected(&lock(), &roots, host_state);
            // Script insertion steps (HTML §4.12.1) apply to insertBefore too.
            #[cfg(any(feature = "js", feature = "native-vm"))]
            {
                let pending = {
                    let doc = lock();
                    doc.try_node(inserted)
                        .and_then(|n| n.as_element())
                        .filter(|el| {
                            el.local_name.eq_ignore_ascii_case("script")
                                && el.get_attribute("nomodule").is_none()
                        })
                        .map(|el| {
                            let src = el.get_attribute("src").map(str::to_owned);
                            let text = if src.is_none() {
                                doc.text_content(inserted)
                            } else {
                                String::new()
                            };
                            crate::host::PendingScript {
                                node: inserted,
                                src,
                                text,
                                is_module: el
                                    .get_attribute("type")
                                    .is_some_and(|t| t.eq_ignore_ascii_case("module")),
                                integrity: el.get_attribute("integrity").map(str::to_owned),
                            }
                        })
                };
                if let Some(script) = pending {
                    host_state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .pending_scripts
                        .push(script);
                }
            }
            wrap_node(inserted, node_proto, heap)
        }
        339 => {
            // WHATWG DOM §4.2.3: replaceChild(node, child) returns the removed child.
            let Some(new_node) = args.first().and_then(|v| node_from(*v, heap)) else {
                return Some(Value::Undefined);
            };
            let Some(old_node) = args.get(1).and_then(|v| node_from(*v, heap)) else {
                return Some(Value::Undefined);
            };
            let roots = insertion_roots(&lock(), new_node);
            {
                let doc = lock();
                super::dom_upgrade::queue_disconnected(&doc, &[old_node], host_state);
            }
            let removed = lock().replace_node(nid, new_node, old_node).ok();
            super::dom_upgrade::queue_connected(&lock(), &roots, host_state);
            wrap_opt(removed, node_proto, heap)
        }
        340 => {
            let deep = args.first().is_some_and(|v| v.to_bool(heap));
            let mut doc = lock();
            let clone = doc.clone_node(nid, deep);
            drop(doc);
            match clone {
                Some(clone) => {
                    let doc = lock();
                    wrap_node_in(&doc, clone, node_proto, heap)
                }
                None => Value::Null,
            }
        }
        341 => {
            let Some(other) = args.first().and_then(|v| node_from(*v, heap)) else {
                return Some(Value::Bool(false));
            };
            Value::Bool(is_inclusive_ancestor(&lock(), nid, other))
        }
        342 => Value::Bool(lock().children(nid).next().is_some()),
        343 => {
            // WHATWG DOM §4.4.6: ChildNode.remove() detaches the node.
            let mut doc = lock();
            super::dom_upgrade::queue_disconnected(&doc, &[nid], host_state);
            doc.detach(nid);
            Value::Undefined
        }
        344 => {
            let doc = lock();
            let mut root = nid;
            while let Some(parent) = doc.try_node(root).and_then(|n| n.parent) {
                root = parent;
            }
            wrap_node_in(&doc, root, node_proto, heap)
        }
        345 => {
            let selector = args.first().map_or_else(String::new, |v| v.format(heap));
            let doc = lock();
            Value::Bool(node_matches(&doc, nid, &selector))
        }
        346 => {
            let selector = args.first().map_or_else(String::new, |v| v.format(heap));
            let doc = lock();
            let mut current = Some(nid);
            let mut found = None;
            while let Some(candidate) = current {
                if node_matches(&doc, candidate, &selector) {
                    found = Some(candidate);
                    break;
                }
                // `closest` stops at the tree root: it never crosses to a host.
                current = doc.try_node(candidate).and_then(|n| n.parent);
            }
            found.map_or(Value::Null, |node| {
                wrap_node_in(&doc, node, node_proto, heap)
            })
        }
        347 | 348 => {
            let selector = args.first().map_or_else(String::new, |v| v.format(heap));
            let doc = lock();
            // Scope the query to the node's own tree: a shadow root is not
            // reachable from the document root, so a document-wide query misses it.
            let nodes: Vec<NodeId> = doc
                .descendants(nid)
                .filter(|&candidate| node_matches(&doc, candidate, &selector))
                .collect();
            if id == 347 {
                return Some(nodes.first().copied().map_or(Value::Null, |node| {
                    wrap_node_in(&doc, node, node_proto, heap)
                }));
            }
            let wrapped = nodes
                .into_iter()
                .map(|node| wrap_node_in(&doc, node, node_proto, heap))
                .collect();
            Value::Obj(heap.alloc_array(wrapped))
        }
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
        666 | 667 => {
            // HTMLDialogElement.show()/showModal() (HTML §4.14.4): reveal by
            // setting `open`; showModal additionally records modal state so
            // the render pipeline paints ::backdrop and top-layer order.
            {
                let mut guard = lock();
                if let Some(element) = guard.try_node_mut(nid).and_then(|n| n.as_element_mut()) {
                    element.set_attribute(Attribute::new("open", ""), true);
                    if id == 667 {
                        element.set_attribute(Attribute::new("data-megi-modal", ""), true);
                    }
                }
            }
            queue_dialog_event(host_state, nid, "toggle");
            Value::Undefined
        }
        668 => {
            // HTMLDialogElement.close(returnValue)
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
            queue_dialog_event(host_state, nid, "close");
            Value::Undefined
        }
        669 => {
            let value = lock()
                .try_node(nid)
                .and_then(|n| n.as_element())
                .and_then(|e| e.get_attribute("data-megi-return-value"))
                .unwrap_or_default()
                .to_owned();
            Value::Str(heap.intern(&value))
        }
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
