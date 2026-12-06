//! Safe-Rust `ArrayBuffer` and `TypedArray` (`Uint8Array`, `Uint8ClampedArray`,
//! `Int32Array`, `Float64Array`) for Megi's native JS VM. Zero `unsafe`.

use super::heap::{Heap, JsObject};
use super::value::{ObjId, Value};

/// `JsObject::bytes_kind` tags.
pub(super) const KIND_ARRAY_BUFFER: u8 = 0;
pub(super) const KIND_UINT8: u8 = 1;
pub(super) const KIND_UINT8_CLAMPED: u8 = 2;
pub(super) const KIND_INT32: u8 = 3;
pub(super) const KIND_FLOAT64: u8 = 4;

/// Element width in bytes for a `bytes_kind` tag.
#[must_use]
pub(super) const fn elem_size(kind: u8) -> usize {
    match kind {
        KIND_INT32 => 4,
        KIND_FLOAT64 => 8,
        _ => 1,
    }
}

/// Returns `byteLength` or `length` for an `ArrayBuffer`/`TypedArray` object.
#[must_use]
pub(super) fn typed_prop(obj: &JsObject, name: &str) -> Option<Value> {
    let bytes = obj.bytes.as_ref()?;
    if name == "byteLength" {
        return Some(Value::Int(bytes.len() as i32));
    }
    if name == "length" && obj.bytes_kind > 0 {
        return Some(Value::Int((bytes.len() / elem_size(obj.bytes_kind)) as i32));
    }
    None
}

/// Installs global constructors (`ArrayBuffer`, `Uint8Array`, `Uint8ClampedArray`,
/// `Int32Array`, `Float64Array`).
pub(super) fn install_typed_array_builtins(heap: &mut Heap, global_obj: ObjId) {
    for (name, id) in [
        ("ArrayBuffer", 210_u16),
        ("Uint8Array", 211),
        ("Uint8ClampedArray", 212),
        ("Int32Array", 213),
        ("Float64Array", 214),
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

/// Reads an indexed numeric element from a `TypedArray` (returns `Undefined` for `ArrayBuffer`).
#[must_use]
pub(super) fn typed_get(obj: &JsObject, idx: usize) -> Value {
    let Some(bytes) = &obj.bytes else {
        return Value::Undefined;
    };
    let stride = elem_size(obj.bytes_kind);
    let offset = idx.saturating_mul(stride);
    let Some(slice) = bytes.get(offset..offset + stride) else {
        return Value::Undefined;
    };
    match obj.bytes_kind {
        KIND_UINT8 | KIND_UINT8_CLAMPED => Value::Int(i32::from(slice[0])),
        KIND_INT32 => {
            let arr: [u8; 4] = slice.try_into().unwrap_or([0; 4]);
            Value::Int(i32::from_le_bytes(arr))
        }
        KIND_FLOAT64 => {
            let arr: [u8; 8] = slice.try_into().unwrap_or([0; 8]);
            Value::from_f64(f64::from_le_bytes(arr))
        }
        _ => Value::Undefined,
    }
}

/// Writes an indexed numeric element into a `TypedArray`.
pub(super) fn typed_set(obj: &mut JsObject, idx: usize, num: f64) {
    let stride = elem_size(obj.bytes_kind);
    let Some(bytes) = &mut obj.bytes else {
        return;
    };
    let offset = idx.saturating_mul(stride);
    let Some(slice) = bytes.get_mut(offset..offset + stride) else {
        return;
    };
    match obj.bytes_kind {
        KIND_UINT8 => slice[0] = (num as i64) as u8,
        KIND_UINT8_CLAMPED => {
            let clamped = if num.is_nan() {
                0
            } else {
                num.round().clamp(0.0, 255.0) as u8
            };
            slice[0] = clamped;
        }
        KIND_INT32 => {
            let v = if num.is_finite() {
                num as i64 as i32
            } else {
                0
            };
            slice.copy_from_slice(&v.to_le_bytes());
        }
        KIND_FLOAT64 => slice.copy_from_slice(&num.to_le_bytes()),
        _ => {}
    }
}

/// Dispatches `ArrayBuffer` (210), TypedArray constructors (211..=214), and methods (215..=217).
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
        211..=214 => {
            let kind = match id {
                211 => KIND_UINT8,
                212 => KIND_UINT8_CLAMPED,
                213 => KIND_INT32,
                _ => KIND_FLOAT64,
            };
            construct_typed(kind, args.first().copied(), heap)
        }
        215 | 216 => slice_typed(this_val, args, heap),
        217 => {
            set_from_source(this_val, args, heap);
            Value::Undefined
        }
        _ => Value::Undefined,
    }
}

fn construct_typed(kind: u8, arg: Option<Value>, heap: &mut Heap) -> Value {
    let stride = elem_size(kind);
    match arg {
        Some(Value::Obj(oid)) => {
            if let Some(src_bytes) = heap.object(oid).and_then(|o| o.bytes.clone()) {
                let src_kind = heap.object(oid).map_or(KIND_ARRAY_BUFFER, |o| o.bytes_kind);
                if src_kind == KIND_ARRAY_BUFFER {
                    let aligned = (src_bytes.len() / stride) * stride;
                    return Value::Obj(heap.alloc_bytes(src_bytes[..aligned].to_vec(), kind));
                }
                let src_len = src_bytes.len() / elem_size(src_kind);
                let mut dst = heap.alloc_bytes(vec![0_u8; src_len * stride], kind);
                let vals: Vec<f64> = (0..src_len)
                    .filter_map(|i| heap.object(oid).map(|o| typed_get(o, i).to_f64(heap)))
                    .collect();
                if let Some(obj) = heap.object_mut(dst) {
                    for (i, n) in vals.into_iter().enumerate() {
                        typed_set(obj, i, n);
                    }
                } else {
                    dst = heap.alloc_bytes(Vec::new(), kind);
                }
                Value::Obj(dst)
            } else if let Some(elems) = heap.array_elements(oid).map(<[Value]>::to_vec) {
                let nums: Vec<f64> = elems.iter().map(|v| v.to_f64(heap)).collect();
                let oid_out = heap.alloc_bytes(vec![0_u8; nums.len() * stride], kind);
                if let Some(obj) = heap.object_mut(oid_out) {
                    for (i, n) in nums.into_iter().enumerate() {
                        typed_set(obj, i, n);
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
    } else if let Some((len, _)) = heap.object(src_id).and_then(|o| {
        o.bytes
            .as_ref()
            .map(|b| (b.len() / elem_size(o.bytes_kind), ()))
    }) {
        (0..len)
            .filter_map(|i| heap.object(src_id).map(|o| typed_get(o, i).to_f64(heap)))
            .collect()
    } else {
        Vec::new()
    };
    if let Some(dst) = heap.object_mut(dst_id) {
        for (i, n) in nums.into_iter().enumerate() {
            typed_set(dst, offset + i, n);
        }
    }
}
