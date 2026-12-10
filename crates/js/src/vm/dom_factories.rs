//! Document-level node factories for the native VM.
//!
//! Split from `extended.rs` (AGENTS.md §4). These natives do not need a node
//! receiver: `Document` is a plain host object in this VM.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Document, Namespace, NodeKind};

use super::dom_host_state::node_from;
use super::dom_interfaces::wrap_node_in;
use super::heap::Heap;
use super::value::{ObjId, Value};

/// Dispatches the factory ids; `None` means "not mine".
pub(super) fn call_factory(
    id: u16,
    args: &[Value],
    node_proto: ObjId,
    doc_mutex: &Arc<Mutex<Document>>,
    heap: &mut Heap,
) -> Option<Value> {
    match id {
        // WHATWG DOM §4.5.1: createElementNS(namespace, qualifiedName).
        990 => {
            let namespace = match args.first().copied().unwrap_or(Value::Null) {
                Value::Str(sid) => match heap.get_str(sid) {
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
        // createComment / createDocumentFragment / createProcessingInstruction.
        462 | 463 | 985 => {
            let text = args.first().map_or_else(String::new, |v| v.format(heap));
            let mut doc = doc_mutex.lock().unwrap_or_else(PoisonError::into_inner);
            let node = match id {
                462 => doc.create_comment(&text),
                463 => doc.create_document_fragment(),
                _ => {
                    let data = args.get(1).map_or_else(String::new, |v| v.format(heap));
                    doc.create_node(NodeKind::ProcessingInstruction { target: text, data })
                }
            };
            let value = wrap_node_in(&doc, node, node_proto, heap);
            drop(doc);
            Some(value)
        }
        _ => None,
    }
}
