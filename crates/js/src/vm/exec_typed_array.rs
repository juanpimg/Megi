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
        215 | 216 => slice_typed(this_val, args, heap),
        217 => {
            set_from_source(this_val, args, heap);
            Value::Undefined
        }
        _ => Value::Undefined,
    }
}

fn construct_typed(kind: u8, args: &[Value], heap: &mut Heap) -> Value {
    let stride = elem_size(kind);
    match args.first().copied() {
        Some(Value::Obj(oid)) => {
            if let Some(raw_bytes) = heap.object(oid).and_then(|o| o.bytes.clone()) {
                // View construction `new Uint8Array(buffer, offset, length)`:
                // slice the requested window out of the source bytes.
                let mut byte_offset = 0_usize;
                let src_bytes: Vec<u8> = if args.len() > 1 {
                    let offset = args.get(1).map_or(0, |v| v.to_i32(heap).max(0) as usize);
                    byte_offset = offset;
                    let len = args
                        .get(2)
                        .map_or(raw_bytes.len().saturating_sub(offset), |v| {
                            v.to_i32(heap).max(0) as usize
                        });
                    raw_bytes
                        .get(offset..offset.saturating_add(len).min(raw_bytes.len()))
                        .unwrap_or(&[])
                        .to_vec()
                } else {
                    raw_bytes
                };
                let src_kind = heap.object(oid).map_or(KIND_ARRAY_BUFFER, |o| o.bytes_kind);
                if src_kind == KIND_ARRAY_BUFFER {
                    let aligned = (src_bytes.len() / stride) * stride;
                    let view = heap.alloc_bytes(src_bytes[..aligned].to_vec(), kind);
                    heap.views.push((view, oid, byte_offset, aligned));
                    return Value::Obj(view);
                }
                let src_len = src_bytes.len() / elem_size(src_kind);
                let mut dst = heap.alloc_bytes(vec![0_u8; src_len * stride], kind);
                let vals: Vec<f64> = (0..src_len)
                    .filter_map(|i| typed_get(&src_bytes, src_kind, i).map(|e| e.as_f64()))
                    .collect();
                if let Some(obj) = heap.object_mut(dst) {
                    let okind = obj.bytes_kind;
                    if let Some(b) = &mut obj.bytes {
                        for (i, n) in vals.into_iter().enumerate() {
                            typed_set(b, okind, i, n);
                        }
                    }
                } else {
                    dst = heap.alloc_bytes(Vec::new(), kind);
                }
                Value::Obj(dst)
            } else if let Some(elems) = heap.array_elements(oid).map(<[Value]>::to_vec) {
                let nums: Vec<f64> = elems.iter().map(|v| v.to_f64(heap)).collect();
                let oid_out = heap.alloc_bytes(vec![0_u8; nums.len() * stride], kind);
                if let Some(obj) = heap.object_mut(oid_out) {
                    let okind = obj.bytes_kind;
                    if let Some(b) = &mut obj.bytes {
                        for (i, n) in nums.into_iter().enumerate() {
                            typed_set(b, okind, i, n);
                        }
                    }
                }
                Value::Obj(oid_out)
            } else {
                Value::Obj(heap.alloc_bytes(Vec::new(), kind))
            }
        }
        other => {
            let count = other
                .map_or(0, |v| v.to_i32(heap).max(0) as usize)
                .min(4 * 1024 * 1024);
            Value::Obj(heap.alloc_bytes(vec![0_u8; count * stride], kind))
        }
    }
}

fn slice_typed(this_val: Value, args: &[Value], heap: &mut Heap) -> Value {
    let Value::Obj(oid) = this_val else {
        return Value::Undefined;
    };
    let Some((kind, len)) = heap.object(oid).and_then(|o| {
        let b = o.bytes.as_ref()?;
        Some((o.bytes_kind, b.len() / elem_size(o.bytes_kind)))
    }) else {
        return Value::Undefined;
    };
    let norm = |raw: i32| -> usize {
        if raw < 0 {
            (len as isize + raw as isize).max(0) as usize
        } else {
            (raw as usize).min(len)
        }
    };
    let start = args.first().map_or(0, |v| norm(v.to_i32(heap)));
    let end = args.get(1).map_or(len, |v| norm(v.to_i32(heap))).max(start);
    let stride = elem_size(kind);
    let sliced = heap
        .object(oid)
        .and_then(|o| o.bytes.as_ref())
        .and_then(|b| b.get(start * stride..end * stride))
        .unwrap_or(&[])
        .to_vec();
    Value::Obj(heap.alloc_bytes(sliced, kind))
}

fn set_from_source(this_val: Value, args: &[Value], heap: &mut Heap) {
    let Value::Obj(dst_id) = this_val else {
        return;
    };
    let Some(Value::Obj(src_id)) = args.first().copied() else {
        return;
    };
    let offset = args.get(1).map_or(0, |v| v.to_i32(heap).max(0) as usize);
    let nums: Vec<f64> = if let Some(elems) = heap.array_elements(src_id) {
        elems.iter().map(|v| v.to_f64(heap)).collect()
    } else if let Some((src_bytes, src_kind)) = heap
        .object(src_id)
        .and_then(|o| o.bytes.clone().map(|b| (b, o.bytes_kind)))
    {
        let len = src_bytes.len() / elem_size(src_kind);
        (0..len)
            .filter_map(|i| typed_get(&src_bytes, src_kind, i).map(|e| e.as_f64()))
            .collect()
    } else {
        Vec::new()
    };
    if let Some(dst) = heap.object_mut(dst_id) {
        let dkind = dst.bytes_kind;
        if let Some(b) = &mut dst.bytes {
            for (i, n) in nums.into_iter().enumerate() {
                typed_set(b, dkind, offset + i, n);
            }
        }
    }
}
