//! Document-level node factories for the native VM.
//!
//! Split from `extended.rs` (AGENTS.md §4). These natives do not need a node
//! receiver: `Document` is a plain host object in this VM.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Document, Namespace, NodeKind};

use super::dom_host_state::node_from;
use super::dom_interfaces::{proto_on, wrap_node_in};
use super::heap::Heap;
use super::value::{ObjId, Value};

/// Dispatches the factory ids; `None` means "not mine".
pub(super) fn call_factory(
    id: u16,
    this_val: Value,
    args: &[Value],
    node_proto: ObjId,
    doc_mutex: &Arc<Mutex<Document>>,
    heap: &mut Heap,
) -> Option<Value> {
    match id {
        // WHATWG DOM §4.5.1: createElementNS(namespace, qualifiedName).
        990 => {
            let namespace = match args.first().copied().unwrap_or(Value::Null) {
                Value::Str(sid) => match &*heap.get_str(sid) {
                    "http://www.w3.org/1999/xhtml" => Namespace::Html,
                    "http://www.w3.org/2000/svg" => Namespace::Svg,
                    "http://www.w3.org/1998/Math/MathML" => Namespace::MathMl,
                    "http://www.w3.org/1999/xlink" => Namespace::XLink,
                    "http://www.w3.org/2000/xmlns/" => Namespace::Xmlns,
                    "" => Namespace::None,
                    _ => Namespace::Xml,
                },
                _ => Namespace::None,
            };
            let qualified = args
                .get(1)
                .map_or_else(String::new, |value| value.format(heap));
            let (prefix, local_name) = qualified
                .split_once(':')
                .map_or((None, qualified.as_str()), |(prefix, local)| {
                    (Some(prefix.to_owned()), local)
                });
            let mut doc = doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
            let node = doc.create_element(namespace, local_name, Vec::new());
            if let Some(element) = doc.try_node_mut(node).and_then(|n| n.as_element_mut()) {
                element.prefix = prefix;
            }
            let value = wrap_node_in(&doc, node, node_proto, heap);
            drop(doc);
            Some(value)
        }
        // WHATWG DOM §4.5.3: importNode(node, deep).
        986 => {
            let Some(source) = args.first().and_then(|v| node_from(*v, heap)) else {
                return Some(Value::Undefined);
            };
            let deep = args.get(1).is_some_and(|v| v.to_bool(heap));
            let mut doc = doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
            let clone = doc.clone_node(source, deep);
            let value = clone.map_or(Value::Null, |clone| {
                wrap_node_in(&doc, clone, node_proto, heap)
            });
            drop(doc);
            Some(value)
        }
        // DOMParser constructor (HTML §6.4): a parser object with parseFromString.
        993 => {
            let parser = heap.alloc_object(None);
            let key = heap.intern("parseFromString");
            heap.set_prop(parser, key, Value::NativeFunc(994));
            Some(Value::Obj(parser))
        }
        // parseFromString(markup, type): parses into a detached fragment of the
        // realm's document (a second Document is not representable in this
        // single-document realm) and returns a Document-interface facade.
        994 => {
            let markup = args.first().map_or_else(String::new, |v| v.format(heap));
            let fragment = {
                let mut doc = doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
                let context = doc.create_element(Namespace::Html, "div", Vec::new());
                let _ = megi_html::set_inner_html(&mut doc, context, &markup);
                let fragment = doc.create_document_fragment();
                let children: Vec<_> = doc.children_ids(context).collect();
                for child in children {
                    let _ = doc.append_child(fragment, child);
                }
                fragment
            };
            let document_proto = proto_on(heap, node_proto, "__megiProtoDocument");
            let facade = heap.alloc_object(document_proto.or(Some(node_proto)));
            let node_key = heap.intern("__node");
            heap.set_prop(facade, node_key, Value::from_f64(f64::from(fragment.get())));
            let key = heap.intern("getElementById");
            heap.set_prop(facade, key, Value::NativeFunc(995));
            Some(Value::Obj(facade))
        }
        // Document-facade getElementById: scoped to the parsed fragment.
        995 => {
            let wanted = args.first().map_or_else(String::new, |v| v.format(heap));
            let Some(root) = node_from(this_val, heap) else {
                return Some(Value::Null);
            };
            let found = {
                let doc = doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
                doc.descendants(root).find(|&candidate| {
                    doc.try_node(candidate)
                        .and_then(|node| node.as_element())
                        .and_then(|element| element.get_attribute("id"))
                        .as_deref()
                        == Some(wanted.as_str())
                })
            };
            Some(found.map_or(Value::Null, |node| {
                let doc = doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
                wrap_node_in(&doc, node, node_proto, heap)
            }))
        }
        // createComment / createDocumentFragment / createProcessingInstruction.
        462 | 463 | 985 => {
            let mut doc = doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
            let node = match id {
                462 => {
                    let units: Vec<u16> = match args.first() {
                        Some(Value::Str(sid)) => heap.get_units(*sid).to_vec(),
                        Some(other) => other.format_units(heap),
                        None => Vec::new(),
                    };
                    doc.create_comment_units(&units)
                }
                463 => doc.create_document_fragment(),
                _ => {
                    let target = args.first().map_or_else(String::new, |v| v.format(heap));
                    let data: Vec<u16> = match args.get(1) {
                        Some(Value::Str(sid)) => heap.get_units(*sid).to_vec(),
                        Some(other) => other.format_units(heap),
                        None => Vec::new(),
                    };
                    doc.create_node(NodeKind::ProcessingInstruction { target, data })
                }
            };
            let value = wrap_node_in(&doc, node, node_proto, heap);
            drop(doc);
            Some(value)
        }
        _ => None,
    }
}
