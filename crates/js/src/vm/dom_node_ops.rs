//! Core DOM node & query operations (`document.getElementById`, `querySelector`,
//! `textContent`, `innerHTML`, `outerHTML`, attributes, children/siblings) for `DomRuntime`.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Attribute, Document, Namespace, NodeId, NodeKind, ShadowRootMode};

use super::dom_host_state::{
    NativeHostState, install_accessor, node_from, prop_by_name, query_selector, wrap_node,
};
use super::heap::Heap;
use super::value::{ObjId, Value};

fn wrap_opt(id: Option<NodeId>, node_proto: ObjId, heap: &mut Heap) -> Value {
    id.map_or(Value::Null, |nid| wrap_node(nid, node_proto, heap))
}

/// Simple selector match used by `matches`/`closest`/`querySelector`:
/// `#id`, `.class` or a tag name (the VM has no CSS engine dependency).
fn node_matches(doc: &Document, node: NodeId, selector: &str) -> bool {
    let Some(element) = doc.try_node(node).and_then(|n| n.as_element()) else {
        return false;
    };
    if let Some(id) = selector.strip_prefix('#') {
        element.get_attribute("id") == Some(id)
    } else if let Some(class) = selector.strip_prefix('.') {
        element
            .get_attribute("class")
            .is_some_and(|value| value.split_whitespace().any(|token| token == class))
    } else {
        element.local_name.eq_ignore_ascii_case(selector)
    }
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

pub(super) fn call_dom(
    id: u16,
    this_val: Value,
    args: &[Value],
    node_proto: ObjId,
    doc_mutex: &Arc<Mutex<Document>>,
    host_state: &Arc<Mutex<NativeHostState>>,
    heap: &mut Heap,
) -> Value {
    let lock = || doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
    match id {
        300 => wrap_opt(lock().body(), node_proto, heap),
        301 => wrap_opt(lock().head(), node_proto, heap),
        302 => wrap_opt(lock().document_element(), node_proto, heap),
        303 => {
            let title = {
                let doc = lock();
                doc.get_elements_by_tag_name("title")
                    .first()
                    .map_or_else(String::new, |&tid| doc.text_content(tid))
            };
            Value::Str(heap.intern(&title))
        }
        304 => {
            let text = args.first().map_or_else(String::new, |v| v.format(heap));
            let mut doc = lock();
            if let Some(&tid) = doc.get_elements_by_tag_name("title").first() {
                let _ = doc.set_text_content(tid, &text);
            } else if let Some(hid) = doc.head() {
                let tid = doc.create_element(Namespace::Html, "title", Vec::new());
                let _ = doc.append_child(hid, tid);
                let _ = doc.set_text_content(tid, &text);
            }
            Value::Undefined
        }
        305 => {
            let needle = args.first().map_or_else(String::new, |v| v.format(heap));
            let found = lock().get_element_by_id(&needle);
            wrap_opt(found, node_proto, heap)
        }
        306..=309 => query_dom(id, args, node_proto, doc_mutex, heap),
        310 | 311 => {
            let s = args.first().map_or_else(String::new, |v| v.format(heap));
            let cap = host_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .max_dom_nodes;
            let mut doc = lock();
            if cap.is_some_and(|limit| doc.len() >= limit) {
                return Value::Null;
            }
            let nid = if id == 310 {
                doc.create_element(Namespace::Html, &s, Vec::new())
            } else {
                doc.create_text_node(&s)
            };
            wrap_node(nid, node_proto, heap)
        }
        _ => call_node(id, this_val, args, node_proto, doc_mutex, host_state, heap),
    }
}

fn query_dom(
    id: u16,
    args: &[Value],
    node_proto: ObjId,
    doc_mutex: &Arc<Mutex<Document>>,
    heap: &mut Heap,
) -> Value {
    let selector = args.first().map_or_else(String::new, |v| v.format(heap));
    let doc = doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
    let nodes = match id {
        306 => doc.get_elements_by_tag_name(&selector),
        307 => doc.get_elements_by_class_name(&selector),
        _ => query_selector(&doc, &selector),
    };
    if id == 308 {
        return wrap_opt(nodes.first().copied(), node_proto, heap);
    }
    let wrapped = nodes
        .into_iter()
        .map(|n| wrap_node(n, node_proto, heap))
        .collect();
    Value::Obj(heap.alloc_array(wrapped))
}

fn call_node(
    id: u16,
    this_val: Value,
    args: &[Value],
    node_proto: ObjId,
    doc_mutex: &Arc<Mutex<Document>>,
    host_state: &Arc<Mutex<NativeHostState>>,
    heap: &mut Heap,
) -> Value {
    let Some(nid) = node_from(this_val, heap) else {
        return Value::Undefined;
    };
    let lock = || doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
    match id {
        312 => Value::Str(heap.intern(&lock().text_content(nid))),
        313 => {
            let text = args.first().map_or_else(String::new, |v| v.format(heap));
            let _ = lock().set_text_content(nid, &text);
            Value::Undefined
        }
        314 => Value::Str(heap.intern(&megi_html::serialize_fragment(&lock(), nid))),
        315 => {
            let html = args.first().map_or_else(String::new, |v| v.format(heap));
            let _ = megi_html::set_inner_html(&mut lock(), nid, &html);
            Value::Undefined
        }
        316 => Value::Str(heap.intern(&megi_html::serialize_outer_html(&lock(), nid))),
        317 | 319 | 334 | 336 => {
            let attr = match id {
                317 => "id",
                319 => "class",
                334 => "src",
                _ => "type",
            };
            let s = lock()
                .try_node(nid)
                .and_then(|n| n.as_element())
                .and_then(|e| e.get_attribute(attr))
                .unwrap_or("")
                .to_owned();
            Value::Str(heap.intern(&s))
        }
        318 | 320 | 335 | 337 => {
            let attr = match id {
                318 => "id",
                320 => "class",
                335 => "src",
                _ => "type",
            };
            let val = args.first().map_or_else(String::new, |v| v.format(heap));
            if let Some(el) = lock().try_node_mut(nid).and_then(|n| n.as_element_mut()) {
                el.set_attribute(Attribute::new(attr, &val), true);
            }
            Value::Undefined
        }
        321 => {
            let name = lock()
                .try_node(nid)
                .and_then(|n| n.as_element())
                .map_or_else(|| "#text".to_owned(), |e| e.local_name.to_uppercase());
            Value::Str(heap.intern(&name))
        }
        322 => {
            let children: Vec<Value> = {
                let doc = lock();
                doc.children_ids(nid)
                    .filter(|&cid| doc.try_node(cid).and_then(|n| n.as_element()).is_some())
                    .map(|cid| wrap_node(cid, node_proto, heap))
                    .collect()
            };
            Value::Obj(heap.alloc_array(children))
        }
        323..=325 => {
            let rel = lock().try_node(nid).and_then(|n| match id {
                323 => n.parent,
                324 => n.first_child,
                _ => n.next_sibling,
            });
            wrap_opt(rel, node_proto, heap)
        }
        326 => {
            let Some(attr) = args.first().map(|v| v.format(heap)) else {
                return Value::Null;
            };
            lock()
                .try_node(nid)
                .and_then(|n| n.as_element())
                .and_then(|e| e.get_attribute(&attr))
                .map_or(Value::Null, |v| Value::Str(heap.intern(v)))
        }
        327 => {
            if let (Some(k), Some(v)) = (
                args.first().map(|v| v.format(heap)),
                args.get(1).map(|v| v.format(heap)),
            ) && let Some(el) = lock().try_node_mut(nid).and_then(|n| n.as_element_mut())
            {
                el.set_attribute(Attribute::new(&k, &v), true);
            }
            Value::Undefined
        }
        328 => {
            if let Some(k) = args.first().map(|v| v.format(heap))
                && let Some(el) = lock().try_node_mut(nid).and_then(|n| n.as_element_mut())
            {
                el.remove_attribute(&k);
            }
            Value::Undefined
        }
        329 => Value::Bool(args.first().map(|v| v.format(heap)).is_some_and(|k| {
            lock()
                .try_node(nid)
                .and_then(|n| n.as_element())
                .is_some_and(|e| e.get_attribute(&k).is_some())
        })),
        330 => {
            let Some(child_val) = args.first().copied() else {
                return Value::Undefined;
            };
            if let Some(cid) = node_from(child_val, heap) {
                let mut doc = lock();
                doc.append_child(nid, cid);
                #[cfg(any(feature = "js", feature = "native-vm"))]
                if let Some(el) = doc.try_node(cid).and_then(|n| n.as_element())
                    && el.local_name.eq_ignore_ascii_case("script")
                {
                    let src = el.get_attribute("src").map(str::to_owned);
                    let is_module = el
                        .get_attribute("type")
                        .is_some_and(|t| t.eq_ignore_ascii_case("module"));
                    let integrity = el.get_attribute("integrity").map(str::to_owned);
                    let text = if src.is_none() {
                        doc.text_content(cid)
                    } else {
                        String::new()
                    };
                    drop(doc);
                    host_state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .pending_scripts
                        .push(crate::host::PendingScript {
                            node: cid,
                            src,
                            text,
                            is_module,
                            integrity,
                        });
                }
            }
            #[cfg(not(any(feature = "js", feature = "native-vm")))]
            let _ = host_state;
            child_val
        }
        331 => {
            let Some(child_val) = args.first().copied() else {
                return Value::Null;
            };
            if let Some(cid) = node_from(child_val, heap) {
                let _ = lock().remove_child(nid, cid);
            }
            child_val
        }
        338 => {
            // WHATWG DOM §4.2.3: insertBefore(node, child) returns the inserted node.
            let Some(new_node) = args.first().and_then(|v| node_from(*v, heap)) else {
                return Value::Undefined;
            };
            let reference = args.get(1).and_then(|v| node_from(*v, heap));
            let inserted = lock()
                .insert_before_child(nid, new_node, reference)
                .unwrap_or(new_node);
            wrap_node(inserted, node_proto, heap)
        }
        339 => {
            // WHATWG DOM §4.2.3: replaceChild(node, child) returns the removed child.
            let Some(new_node) = args.first().and_then(|v| node_from(*v, heap)) else {
                return Value::Undefined;
            };
            let Some(old_node) = args.get(1).and_then(|v| node_from(*v, heap)) else {
                return Value::Undefined;
            };
            let removed = lock().replace_node(nid, new_node, old_node).ok();
            wrap_opt(removed, node_proto, heap)
        }
        340 => {
            let deep = args.first().is_some_and(|v| v.to_bool(heap));
            let clone = lock().clone_node(nid, deep);
            wrap_opt(clone, node_proto, heap)
        }
        341 => {
            let Some(other) = args.first().and_then(|v| node_from(*v, heap)) else {
                return Value::Bool(false);
            };
            Value::Bool(is_inclusive_ancestor(&lock(), nid, other))
        }
        342 => Value::Bool(lock().children(nid).next().is_some()),
        343 => {
            // WHATWG DOM §4.4.6: ChildNode.remove() detaches the node.
            lock().detach(nid);
            Value::Undefined
        }
        344 => {
            let doc = lock();
            let mut root = nid;
            while let Some(parent) = doc.try_node(root).and_then(|n| n.parent) {
                root = parent;
            }
            wrap_node(root, node_proto, heap)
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
            drop(doc);
            wrap_opt(found, node_proto, heap)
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
            drop(doc);
            if id == 347 {
                return wrap_opt(nodes.first().copied(), node_proto, heap);
            }
            let wrapped = nodes
                .into_iter()
                .map(|node| wrap_node(node, node_proto, heap))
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
        451 => {
            // WHATWG DOM §4.8.2: attachShadow({ mode }) returns the shadow root.
            let mode = match args.first().copied() {
                Some(Value::Obj(init)) => {
                    match prop_by_name(init, "mode", heap)
                        .map(|value| value.format(heap))
                        .as_deref()
                    {
                        Some("closed") => ShadowRootMode::Closed,
                        _ => ShadowRootMode::Open,
                    }
                }
                _ => ShadowRootMode::Open,
            };
            let root = lock().attach_shadow(nid, mode).ok();
            wrap_opt(root, node_proto, heap)
        }
        452 => {
            // WHATWG DOM §4.8.5: element.shadowRoot is null for closed roots.
            let root = lock()
                .shadow_root_data(nid)
                .and_then(|data| (data.mode == ShadowRootMode::Open).then_some(data.root));
            wrap_opt(root, node_proto, heap)
        }
        453 => {
            // HTML §6.1: HTMLElement.slot reflects the slot attribute.
            let name = lock()
                .try_node(nid)
                .and_then(|n| n.as_element())
                .and_then(|e| e.get_attribute("slot"))
                .unwrap_or_default()
                .to_owned();
            Value::Str(heap.intern(&name))
        }
        454 => {
            // Setters receive only the assigned value in this VM.
            let value = args.first().map_or_else(String::new, |v| v.format(heap));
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
            // WHATWG DOM §4.8.5: assignedSlot is null outside a distribution.
            let slot = lock().assigned_slot(nid);
            wrap_opt(slot, node_proto, heap)
        }
        458 => {
            // WHATWG DOM §4.8.4: slot.assign(...nodes) sets manual assignment;
            // with no arguments it restores automatic distribution.
            let nodes: Vec<NodeId> = args
                .iter()
                .filter_map(|value| node_from(*value, heap))
                .collect();
            let _ = lock().assign_slot(nid, nodes);
            Value::Undefined
        }
        456 | 457 => {
            let doc = lock();
            let nodes: Vec<NodeId> = doc
                .assigned_nodes(nid)
                .into_iter()
                .filter(|&node| {
                    id == 456 || doc.try_node(node).and_then(|n| n.as_element()).is_some()
                })
                .collect();
            drop(doc);
            let wrapped = nodes
                .into_iter()
                .map(|node| wrap_node(node, node_proto, heap))
                .collect();
            Value::Obj(heap.alloc_array(wrapped))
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
        _ => Value::Undefined,
    }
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
