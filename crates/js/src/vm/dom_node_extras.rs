//! Node-level bindings missing from the original native VM setup:
//! `Element.getClientRects()` (CSSOM View §3.3) and `Node.ownerDocument`
//! (DOM §4.4). Kept separate so `dom_providers.rs` stays under the size cap.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::Document;

#[cfg(any(feature = "js", feature = "native-vm"))]
use super::dom_host_state::node_from;
use super::dom_host_state::{NativeHostState, install_accessor};
use super::heap::Heap;
use super::value::{ObjId, Value};

/// Installs the extra node bindings on the shared node prototype.
pub(super) fn install_node_extras(heap: &mut Heap, node_proto: ObjId) {
    let key = heap.intern("getClientRects");
    heap.set_prop(node_proto, key, Value::NativeFunc(560));
    install_accessor(heap, node_proto, "ownerDocument", Some(562), None);
}

fn rect_for(
    this_val: Value,
    state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    heap: &Heap,
) -> Option<(f64, f64, f64, f64)> {
    #[cfg(any(feature = "js", feature = "native-vm"))]
    if let Some(nid) = node_from(this_val, heap)
        && let Some(provider) = state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .layout
            .clone()
    {
        let document = doc.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(box_) = provider(&document, nid) {
            return Some((
                f64::from(box_.border_box.0),
                f64::from(box_.border_box.1),
                f64::from(box_.border_box.2),
                f64::from(box_.border_box.3),
            ));
        }
    }
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let _ = (this_val, state, doc, heap);
    None
}

fn dom_rect(heap: &mut Heap, (x, y, width, height): (f64, f64, f64, f64)) -> ObjId {
    let rect = heap.alloc_object(None);
    for (name, value) in [
        ("x", x),
        ("y", y),
        ("left", x),
        ("top", y),
        ("width", width),
        ("height", height),
        ("right", x + width),
        ("bottom", y + height),
    ] {
        let key = heap.intern(name);
        heap.set_prop(rect, key, Value::from_f64(value));
    }
    rect
}

/// Handles native ids `560..=562`: `getClientRects()`, `DOMRectList.item()`
/// and the `ownerDocument` getter.
pub(super) fn handle_client_rect_api(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    heap: &mut Heap,
) -> Value {
    match id {
        560 => {
            let list = heap.alloc_object(None);
            let length = if let Some(rect) = rect_for(this_val, state, doc, heap) {
                let rect = dom_rect(heap, rect);
                let zero = heap.intern("0");
                heap.set_prop(list, zero, Value::Obj(rect));
                1
            } else {
                0
            };
            let length_key = heap.intern("length");
            heap.set_prop(list, length_key, Value::Int(length));
            let item = heap.intern("item");
            heap.set_prop(list, item, Value::NativeFunc(561));
            Value::Obj(list)
        }
        561 => {
            let index = args.first().copied().unwrap_or(Value::Int(0)).to_i32(heap);
            let Value::Obj(list) = this_val else {
                return Value::Undefined;
            };
            let key = heap.intern(&index.to_string());
            heap.get_prop(list, key)
                .map_or(Value::Undefined, |(value, _)| value)
        }
        562 => Value::Obj(state.lock().unwrap_or_else(PoisonError::into_inner).doc_obj),
        _ => Value::Undefined,
    }
}
