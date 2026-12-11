//! Safe-Rust `ArrayBuffer` and `TypedArray` (`Uint8Array`, `Uint8ClampedArray`,
//! `Int32Array`, `Float64Array`) for Megi's native JS VM. Zero `unsafe`.

use super::heap::Heap;
use super::typed_data::{
    KIND_ARRAY_BUFFER, KIND_FLOAT64, KIND_INT8, KIND_INT16, KIND_INT32, KIND_UINT8,
    KIND_UINT8_CLAMPED, KIND_UINT16, KIND_UINT32, elem_size, typed_get, typed_set,
};
use super::value::{ObjId, Value};

/// Installs global constructors (`ArrayBuffer`, `Uint8Array`, `Uint8ClampedArray`,
/// `Int32Array`, `Float64Array`).
pub(super) fn install_typed_array_builtins(heap: &mut Heap, global_obj: ObjId) {
    for (name, id) in [
        ("ArrayBuffer", 210_u16),
        ("Uint8Array", 211),
        ("Uint8ClampedArray", 212),
        ("Int32Array", 213),
        ("Float64Array", 214),
        ("Uint16Array", 724),
        ("Int16Array", 725),
        ("Uint32Array", 726),
        ("Int8Array", 727),
    ] {
        let key = heap.intern(name);
        heap.set_prop(global_obj, key, Value::NativeFunc(id));
    }
}

/// Resolves prototype methods for binary buffer / TypedArray instances.
#[must_use]
pub(super) fn typed_array_method(name: &str) -> Option<u16> {
    match name {
        "subarray" => Some(215),
        "slice" => Some(216),
        "set" => Some(217),
        _ => None,
    }
}

/// Dispatches `ArrayBuffer` (210), TypedArray constructors (211..=214,
/// 724..=727), and methods (215..=217).
pub(super) fn typed_array_builtin(
    id: u16,
    this_val: Value,
    args: &[Value],
    heap: &mut Heap,
) -> Value {
    match id {
        210 => {
            let len = args
                .first()
                .map_or(0, |v| v.to_i32(heap).max(0) as usize)
                .min(16 * 1024 * 1024);
            Value::Obj(heap.alloc_bytes(vec![0_u8; len], KIND_ARRAY_BUFFER))
        }
        211..=214 | 724..=727 => {
            let kind = match id {
                211 => KIND_UINT8,
                212 => KIND_UINT8_CLAMPED,
                213 => KIND_INT32,
                724 => KIND_UINT16,
                725 => KIND_INT16,
                726 => KIND_UINT32,
                727 => KIND_INT8,
                _ => KIND_FLOAT64,
            };
            construct_typed(kind, args, heap)
        }
        215 => slice_typed(this_val, args, heap, true),
        216 => slice_typed(this_val, args, heap, false),
        217 => {
            set_from_source(this_val, args, heap);
            Value::Undefined
        }
        _ => Value::Undefined,
    }
}

fn construct_typed(kind: u8, args: &[Value], heap: &mut Heap) -> Value {
    let stride = elem_size(kind);
    // Fresh zero-filled TypedArray of `count` elements over its own buffer.
    let fresh = |heap: &mut Heap, count: usize| -> ObjId {
        let root = heap.alloc_bytes(vec![0_u8; count * stride], KIND_ARRAY_BUFFER);
        heap.alloc_typed_view(root, 0, count * stride, kind)
    };
    match args.first().copied() {
        Some(Value::Obj(oid)) => {
            let src_kind = heap.object(oid).map_or(KIND_ARRAY_BUFFER, |o| o.bytes_kind);
            if src_kind == KIND_ARRAY_BUFFER && heap.is_byte_backed(oid) {
                // View construction `new Uint8Array(buffer, offset, length)`:
                // a view over the buffer's storage, shared both ways
                // (ECMA-262 §23.2.2).
                let buffer_len = heap.byte_view(oid).map_or(0, |(_, _, len)| len);
                let offset = args.get(1).map_or(0, |v| v.to_i32(heap).max(0) as usize);
                let elems = args.get(2).map_or_else(
                    || buffer_len.saturating_sub(offset) / stride,
                    |v| v.to_i32(heap).max(0) as usize,
                );
                let byte_offset = offset.min(buffer_len);
                let byte_len = (elems * stride).min(buffer_len - byte_offset);
                return Value::Obj(heap.alloc_typed_view(oid, byte_offset, byte_len, kind));
            }
            if let Some((_, _, window)) = heap.typed_window(oid) {
                // TypedArray source: elementwise copy with kind conversion.
                let vals: Vec<f64> = (0..window.len() / elem_size(src_kind))
                    .filter_map(|i| typed_get(window, src_kind, i).map(|e| e.as_f64()))
                    .collect();
                let dst = fresh(heap, vals.len());
                if let Some((_, _, dst_window)) = heap.typed_window_mut(dst) {
                    for (i, n) in vals.into_iter().enumerate() {
                        typed_set(dst_window, kind, i, n);
                    }
                }
                return Value::Obj(dst);
            }
            if let Some(elems) = heap.array_elements(oid).map(<[Value]>::to_vec) {
                let nums: Vec<f64> = elems.iter().map(|v| v.to_f64(heap)).collect();
                let dst = fresh(heap, nums.len());
                if let Some((_, _, dst_window)) = heap.typed_window_mut(dst) {
                    for (i, n) in nums.into_iter().enumerate() {
                        typed_set(dst_window, kind, i, n);
                    }
                }
                return Value::Obj(dst);
            }
            Value::Obj(fresh(heap, 0))
        }
        other => {
            let count = other
                .map_or(0, |v| v.to_i32(heap).max(0) as usize)
                .min(4 * 1024 * 1024);
            Value::Obj(fresh(heap, count))
        }
    }
}

fn slice_typed(this_val: Value, args: &[Value], heap: &mut Heap, shared: bool) -> Value {
    let Value::Obj(oid) = this_val else {
        return Value::Undefined;
    };
    let Some(kind) = heap.object(oid).map(|o| o.bytes_kind) else {
        return Value::Undefined;
    };
    let stride = elem_size(kind);
    let norm = |len: usize, raw: i32| -> usize {
        if raw < 0 {
            (len as isize + raw as isize).max(0) as usize
        } else {
            (raw as usize).min(len)
        }
    };
    if shared {
        // `subarray` (ECMA-262 §23.2.3.24): a view over the same buffer.
        let Some((root, offset, window_len)) = heap.byte_view(oid) else {
            return Value::Undefined;
        };
        let len = window_len / stride;
        let start = args.first().map_or(0, |v| norm(len, v.to_i32(heap)));
        let end = args
            .get(1)
            .map_or(len, |v| norm(len, v.to_i32(heap)))
            .max(start);
        let view =
            heap.alloc_typed_view(root, offset + start * stride, (end - start) * stride, kind);
        return Value::Obj(view);
    }
    // `slice` (ECMA-262 §23.2.3.22): an independent copy.
    let Some((_, _, window)) = heap.typed_window(oid) else {
        return Value::Undefined;
    };
    let len = window.len() / stride;
    let start = args.first().map_or(0, |v| norm(len, v.to_i32(heap)));
    let end = args
        .get(1)
        .map_or(len, |v| norm(len, v.to_i32(heap)))
        .max(start);
    let sliced: Vec<u8> = window[start * stride..end * stride].to_vec();
    let root = heap.alloc_bytes(sliced.clone(), KIND_ARRAY_BUFFER);
    Value::Obj(heap.alloc_typed_view(root, 0, sliced.len(), kind))
}

fn set_from_source(this_val: Value, args: &[Value], heap: &mut Heap) {
    let Value::Obj(dst_id) = this_val else {
        return;
    };
    let Some(Value::Obj(src_id)) = args.first().copied() else {
        return;
    };
    let offset = args.get(1).map_or(0, |v| v.to_i32(heap).max(0) as usize);
    let src_kind = heap
        .object(src_id)
        .map_or(KIND_ARRAY_BUFFER, |o| o.bytes_kind);
    let nums: Vec<f64> = if let Some(elems) = heap.array_elements(src_id) {
        elems.iter().map(|v| v.to_f64(heap)).collect()
    } else if let Some((_, _, window)) = heap.typed_window(src_id) {
        let len = window.len() / elem_size(src_kind);
        (0..len)
            .filter_map(|i| typed_get(window, src_kind, i).map(|e| e.as_f64()))
            .collect()
    } else {
        Vec::new()
    };
    // Writes go through the resolved window so views update shared storage.
    if let Some(kind) = heap.object(dst_id).map(|o| o.bytes_kind)
        && let Some((_, _, window)) = heap.typed_window_mut(dst_id)
    {
        for (i, n) in nums.into_iter().enumerate() {
            typed_set(window, kind, offset + i, n);
        }
    }
}
