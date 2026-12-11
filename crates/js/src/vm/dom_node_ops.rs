//! Core DOM node & query operations (`document.getElementById`, `querySelector`,
//! `textContent`, `innerHTML`, `outerHTML`, attributes, children/siblings) for `DomRuntime`.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Attribute, Document, Namespace, NodeId, NodeKind};

use super::Vm;
use super::dom_host_state::{
    NativeHostState, install_accessor, node_from, query_selector, wrap_node,
};
use super::dom_interfaces::wrap_node_in;
use super::heap::Heap;
use super::value::{ObjId, Value};

/// CharacterData (`data`/`nodeValue`) content in WTF-16 units.
pub(super) fn character_data_units(doc: &Document, nid: NodeId) -> Option<Vec<u16>> {
    doc.try_node(nid).and_then(|node| match &node.kind {
        NodeKind::Text(units) => Some(units.clone()),
        NodeKind::Comment(units) => Some(units.clone()),
        NodeKind::ProcessingInstruction { data: d, .. } => Some(d.clone()),
        _ => None,
    })
}

/// Creates the ProcessingInstruction prototype (child of
/// CharacterData) with its `target` getter, and returns it.
pub(super) fn install_pi_proto(heap: &mut Heap, character_data: ObjId) -> ObjId {
    let pi = heap.alloc_object(Some(character_data));
    install_accessor(
        heap,
        pi,
        "target",
        Some(super::dom_interface_api::ID_PI_TARGET_GET),
        None,
    );
    pi
}

/// `ProcessingInstruction.target` getter value (DOM §4.5).
pub(super) fn pi_target(this_val: Value, doc: &Arc<Mutex<Document>>, vm: &mut Vm) -> Value {
    let target = node_from(this_val, &vm.heap).and_then(|nid| {
        let doc = doc.lock().unwrap_or_else(PoisonError::into_inner);
        doc.try_node(nid).and_then(|node| match &node.kind {
            NodeKind::ProcessingInstruction { target, .. } => Some(target.clone()),
            _ => None,
        })
    });
    match target {
        Some(target) => Value::Str(vm.heap.intern(&target)),
        None => Value::Str(vm.heap.intern("")),
    }
}

/// `CharacterData.data`/`Node.nodeValue` getter value.
pub(super) fn character_data_value(
    id: u16,
    this_val: Value,
    doc: &Arc<Mutex<Document>>,
    vm: &mut Vm,
) -> Value {
    let value = node_from(this_val, &vm.heap).and_then(|nid| {
        let doc = doc.lock().unwrap_or_else(PoisonError::into_inner);
        character_data_units(&doc, nid)
    });
    match (id, value) {
        (_, Some(units)) => Value::Str(vm.heap.intern_units(&units)),
        (super::dom_interface_api::ID_NODE_VALUE_GET, None) => Value::Null,
        _ => Value::Str(vm.heap.intern("")),
    }
}

/// Per-tag IDL accessors installed on tag prototypes: script `text`/
/// `noModule` reflections and image `naturalWidth`/`naturalHeight`.
pub(super) fn install_tag_accessors(heap: &mut Heap, tag_proto: ObjId, tag: &str) {
    match tag {
        "script" => {
            install_accessor(heap, tag_proto, "text", Some(617), Some(618));
            install_accessor(heap, tag_proto, "noModule", Some(619), Some(620));
        }
        "img" => {
            // accessors 1073/1074 = ID_IMG_NATURAL_WIDTH/HEIGHT_GET
            install_accessor(heap, tag_proto, "naturalWidth", Some(1073), None);
            install_accessor(heap, tag_proto, "naturalHeight", Some(1074), None);
        }
        _ => {}
    }
}

pub(super) fn wrap_opt(id: Option<NodeId>, node_proto: ObjId, heap: &mut Heap) -> Value {
    id.map_or(Value::Null, |nid| wrap_node(nid, node_proto, heap))
}

pub(super) fn call_dom(
    id: u16,
    this_val: Value,
    args: &[Value],
    node_proto: ObjId,
    doc_mutex: &Arc<Mutex<Document>>,
    host_state: &Arc<Mutex<NativeHostState>>,
    vm: &mut super::Vm,
) -> Value {
    if let Some(value) =
        super::extended::call_extended(id, this_val, args, node_proto, doc_mutex, host_state, vm)
    {
        return value;
    }
    let heap = &mut vm.heap;
    let lock = || doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
    match id {
        300 => {
            let doc = lock();
            doc.body()
                .map_or(Value::Null, |nid| wrap_node_in(&doc, nid, node_proto, heap))
        }
        301 => {
            let doc = lock();
            doc.head()
                .map_or(Value::Null, |nid| wrap_node_in(&doc, nid, node_proto, heap))
        }
        302 => {
            let doc = lock();
            doc.document_element()
                .map_or(Value::Null, |nid| wrap_node_in(&doc, nid, node_proto, heap))
        }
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
            let doc = lock();
            let found = doc.get_element_by_id(&needle);
            found.map_or(Value::Null, |nid| wrap_node_in(&doc, nid, node_proto, heap))
        }
        306..=309 => query_dom(id, args, node_proto, doc_mutex, heap),
        310 | 311 => {
            let cap = host_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .max_dom_nodes;
            let mut doc = lock();
            if cap.is_some_and(|limit| doc.len() >= limit) {
                return Value::Null;
            }
            let nid = if id == 310 {
                let text = args.first().map_or_else(String::new, |v| v.format(heap));
                doc.create_element(Namespace::Html, &text, Vec::new())
            } else {
                let units: Vec<u16> = match args.first() {
                    Some(Value::Str(sid)) => heap.get_units(*sid).to_vec(),
                    Some(other) => other.format_units(heap),
                    None => Vec::new(),
                };
                doc.create_text_node_units(&units)
            };
            wrap_node_in(&doc, nid, node_proto, heap)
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
        return nodes
            .first()
            .copied()
            .map_or(Value::Null, |nid| wrap_node_in(&doc, nid, node_proto, heap));
    }
    let wrapped = nodes
        .into_iter()
        .map(|n| wrap_node_in(&doc, n, node_proto, heap))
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
    // The `document` object carries no `__node` anchor (setting one would
    // change listener-target resolution), so Node.prototype accessors on
    // it fall back to the document root here.
    let nid = match node_from(this_val, heap) {
        Some(nid) => nid,
        None => {
            let is_document = matches!(this_val, Value::Obj(obj) if {
                let st = host_state.lock().unwrap_or_else(PoisonError::into_inner);
                obj == st.doc_obj
            });
            if !is_document {
                return Value::Undefined;
            }
            doc_mutex
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .root()
        }
    };
    let lock = || doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
    match id {
        471 => {
            // HTML §7.2: the value IDL attribute reflects the value content.
            let value = lock()
                .try_node(nid)
                .and_then(|node| node.as_element())
                .and_then(|element| element.get_attribute("value"))
                .unwrap_or_default();
            Value::Str(heap.intern(&value))
        }
        472 => {
            let value = args.first().map_or_else(String::new, |v| v.format(heap));
            if let Some(element) = lock().try_node_mut(nid).and_then(|n| n.as_element_mut()) {
                element.set_attribute(Attribute::new("value", &value), true);
            }
            Value::Undefined
        }
        312 => Value::Str(heap.intern_units(&lock().text_content_units(nid))),
        313 => {
            let units: Vec<u16> = match args.first() {
                Some(Value::Str(sid)) => heap.get_units(*sid).to_vec(),
                Some(other) => other.format_units(heap),
                None => Vec::new(),
            };
            let _ = lock().set_text_content_units(nid, &units);
            Value::Undefined
        }
        314 => Value::Str(heap.intern_units(&megi_html::serialize_fragment_units(&lock(), nid))),
        315 => {
            let html = args.first().map_or_else(String::new, |v| v.format(heap));
            let mut doc = lock();
            if doc.try_node(nid).and_then(|n| n.as_element()).is_some() {
                let _ = megi_html::set_inner_html(&mut doc, nid, &html);
            } else {
                // WHATWG HTML §4.8.3: ShadowRoot/DocumentFragment innerHTML parses
                // in an HTML context and replaces the fragment's children.
                let context = doc.create_element(Namespace::Html, "div", Vec::new());
                let _ = megi_html::set_inner_html(&mut doc, context, &html);
                let parsed: Vec<NodeId> = doc.children_ids(context).collect();
                let old: Vec<NodeId> = doc.children_ids(nid).collect();
                for child in old {
                    doc.remove_subtree(child);
                }
                for child in parsed {
                    let _ = doc.append_child(nid, child);
                }
                doc.remove_subtree(context);
            }
            Value::Undefined
        }
        316 => Value::Str(heap.intern_units(&megi_html::serialize_outer_html_units(&lock(), nid))),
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
                .unwrap_or_default();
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
            // DOM §3.2 nodeName by node kind.
            let doc = lock();
            let name = doc.try_node(nid).map_or_else(
                || "#text".to_owned(),
                |node| match &node.kind {
                    NodeKind::Element(element) => element.local_name.to_uppercase(),
                    NodeKind::Text(_) => "#text".to_owned(),
                    NodeKind::Comment(_) => "#comment".to_owned(),
                    NodeKind::Document => "#document".to_owned(),
                    NodeKind::DocumentFragment => "#document-fragment".to_owned(),
                    NodeKind::Doctype { name, .. } => name.clone(),
                    NodeKind::ProcessingInstruction { target, .. } => target.clone(),
                },
            );
            Value::Str(heap.intern(&name))
        }
        322 => {
            let doc = lock();
            let children: Vec<Value> = doc
                .children_ids(nid)
                .filter(|&cid| doc.try_node(cid).and_then(|n| n.as_element()).is_some())
                .map(|cid| wrap_node_in(&doc, cid, node_proto, heap))
                .collect();
            Value::Obj(heap.alloc_array(children))
        }
        323..=325 => {
            let doc = lock();
            let rel = doc.try_node(nid).and_then(|n| match id {
                323 => n.parent,
                324 => n.first_child,
                _ => n.next_sibling,
            });
            rel.map_or(Value::Null, |nid| wrap_node_in(&doc, nid, node_proto, heap))
        }
        326 => {
            let Some(attr) = args.first().map(|v| v.format(heap)) else {
                return Value::Null;
            };
            lock()
                .try_node(nid)
                .and_then(|n| n.as_element())
                .and_then(|e| e.get_attribute_units(&attr))
                .map_or(Value::Null, |units| Value::Str(heap.intern_units(units)))
        }
        327 => {
            if let Some(k) = args.first().map(|v| v.format(heap)) {
                let v_units: Vec<u16> = match args.get(1) {
                    Some(Value::Str(sid)) => heap.get_units(*sid).to_vec(),
                    Some(other) => other.format_units(heap),
                    None => Vec::new(),
                };
                let mut doc = lock();
                let old = doc
                    .try_node(nid)
                    .and_then(|n| n.as_element())
                    .and_then(|e| e.get_attribute_units(&k).map(<[u16]>::to_vec));
                if let Some(el) = doc.try_node_mut(nid).and_then(|n| n.as_element_mut()) {
                    el.set_attribute(Attribute::new_units(&k, &v_units), true);
                }
                super::dom_upgrade::queue_attribute_changed(
                    &doc,
                    nid,
                    &k,
                    old.as_deref(),
                    Some(&v_units),
                    heap,
                    host_state,
                );
            }
            Value::Undefined
        }
        328 => {
            if let Some(k) = args.first().map(|v| v.format(heap)) {
                let mut doc = lock();
                let old = doc
                    .try_node(nid)
                    .and_then(|n| n.as_element())
                    .and_then(|e| e.get_attribute_units(&k).map(<[u16]>::to_vec));
                if let Some(el) = doc.try_node_mut(nid).and_then(|n| n.as_element_mut()) {
                    el.remove_attribute(&k);
                }
                super::dom_upgrade::queue_attribute_changed(
                    &doc,
                    nid,
                    &k,
                    old.as_deref(),
                    None,
                    heap,
                    host_state,
                );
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
                // Fragment insertions move the children, not the fragment:
                // capture the real roots before they are reparented.
                let roots: Vec<NodeId> = if matches!(
                    doc.try_node(cid).map(|n| &n.kind),
                    Some(megi_core::NodeKind::DocumentFragment)
                ) {
                    doc.children_ids(cid).collect()
                } else {
                    vec![cid]
                };
                // WHATWG DOM §4.2.3: appendChild is "pre-insert node into parent
                // before null", so a DocumentFragment inserts its children.
                let _ = doc.insert_node(nid, cid, None);
                // Upgrading candidates: an element whose tag now has a custom
                // element prototype adopts it when it is inserted (HTML §4.13.5).
                let tag = doc
                    .try_node(cid)
                    .and_then(|node| node.as_element())
                    .map(|element| element.local_name.to_ascii_lowercase());
                if let Some(tag) = tag
                    && let Some(proto) =
                        super::dom_interfaces::tag_prototype(heap, node_proto, &tag)
                    && let Value::Obj(wrapper) =
                        super::dom_interfaces::wrap_node_in(&doc, cid, node_proto, heap)
                    && heap.object(wrapper).and_then(|object| object.proto) != Some(proto)
                    && let Some(object) = heap.object_mut(wrapper)
                {
                    object.proto = Some(proto);
                }
                super::dom_upgrade::queue_connected(&doc, &roots, host_state);
                #[cfg(feature = "native-vm")]
                if let Some(el) = doc.try_node(cid).and_then(|n| n.as_element())
                    && el.local_name.eq_ignore_ascii_case("script")
                    && el.get_attribute("nomodule").is_none()
                {
                    let src = el.get_attribute("src");
                    let is_module = el
                        .get_attribute("type")
                        .is_some_and(|t| t.eq_ignore_ascii_case("module"));
                    let integrity = el.get_attribute("integrity");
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
            #[cfg(not(feature = "native-vm"))]
            let _ = host_state;
            child_val
        }
        331 => {
            let Some(child_val) = args.first().copied() else {
                return Value::Null;
            };
            if let Some(cid) = node_from(child_val, heap) {
                let mut doc = lock();
                super::dom_upgrade::queue_disconnected(&doc, &[cid], host_state);
                let _ = doc.remove_child(nid, cid);
            }
            child_val
        }
        _ => Value::Undefined,
    }
}
