//! Canvas 2D context prototype, drawing operations and `getImageData`.
//!
//! Split from `dom_net_canvas.rs`/`dom_providers.rs` (AGENTS.md §4).

use std::sync::{Arc, Mutex, PoisonError};

use super::dom_host_state::{NativeHostState, node_from, prop_by_name};
use super::heap::Heap;
use super::value::{ObjId, Value};

/// Installs the shared `CanvasRenderingContext2D` prototype.
pub(super) fn install_canvas_context_proto(heap: &mut Heap) -> ObjId {
    let proto = heap.alloc_object(None);
    for (name, id) in [
        ("fillRect", 414_u16),
        ("clearRect", 415),
        ("strokeRect", 416),
        ("beginPath", 417),
        ("moveTo", 427),
        ("lineTo", 428),
        ("stroke", 429),
        ("fill", 430),
        ("getImageData", 992),
    ] {
        let key = heap.intern(name);
        heap.set_prop(proto, key, Value::NativeFunc(id));
    }
    proto
}

/// Dispatches the canvas drawing ids.
pub(super) fn handle_canvas_op(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    heap: &mut Heap,
) -> Value {
    #[cfg(any(feature = "js", feature = "native-vm"))]
    if let (Some(nid), Value::Obj(oid)) = (node_from(this_val, heap), this_val) {
        let fill_css = read_prop_str(oid, "fillStyle", heap);
        let stroke_css = read_prop_str(oid, "strokeStyle", heap);
        let line_w = prop_by_name(oid, "lineWidth", heap).map_or(1.0, |v| v.to_f64(heap));
        let farg = |i: usize| args.get(i).map_or(0.0, |v| v.to_f64(heap));
        let (x, y, w, h) = (farg(0), farg(1), farg(2), farg(3));
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        st.canvas_store.with_surface_mut(nid, |s| {
            if let Some(css) = fill_css.as_deref().and_then(crate::canvas::Rgba::parse) {
                s.set_paint(true, crate::canvas::PaintStyle::Color(css));
            }
            if let Some(css) = stroke_css.as_deref().and_then(crate::canvas::Rgba::parse) {
                s.set_paint(false, crate::canvas::PaintStyle::Color(css));
            }
            s.set_line_width(line_w);
            match id {
                414 => s.fill_rect(x, y, w, h),
                415 => s.clear_rect(x, y, w, h),
                416 => s.stroke_rect(x, y, w, h),
                417 => s.begin_path(),
                427 => s.move_to(x, y),
                428 => s.line_to(x, y),
                429 => s.stroke_path(),
                430 => s.fill_path(),
                _ => {}
            }
        });
    }
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let _ = (id, this_val, args, state, heap);
    Value::Undefined
}

/// `CanvasRenderingContext2D.getImageData(x, y, w, h)` (WHATWG HTML §4.12.5.1.3):
/// returns an `ImageData`-shaped object over the surface's RGBA pixels.
pub(super) fn get_image_data(
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    heap: &mut Heap,
) -> Value {
    let Some(nid) = node_from(this_val, heap) else {
        return Value::Null;
    };
    let number =
        |index: usize, heap: &Heap| args.get(index).map_or(0.0, |value| value.to_f64(heap));
    let x = number(0, heap) as i64;
    let y = number(1, heap) as i64;
    let width = number(2, heap).max(0.0) as u32;
    let height = number(3, heap).max(0.0) as u32;
    let mut pixels = None;
    {
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        st.canvas_store.with_surface_mut(nid, |surface| {
            pixels = surface.get_image_data(x, y, width, height);
        });
    }
    let Some(pixels) = pixels else {
        return Value::Null;
    };
    let data = heap.alloc_array(
        pixels
            .iter()
            .map(|byte| Value::Int(i32::from(*byte)))
            .collect(),
    );
    let object = heap.alloc_object(None);
    for (name, value) in [
        ("width", Value::Int(width as i32)),
        ("height", Value::Int(height as i32)),
        ("data", Value::Obj(data)),
    ] {
        let key = heap.intern(name);
        heap.set_prop(object, key, value);
    }
    Value::Obj(object)
}

fn read_prop_str(obj: ObjId, key: &str, heap: &Heap) -> Option<String> {
    prop_by_name(obj, key, heap).map(|v| v.format(heap))
}
