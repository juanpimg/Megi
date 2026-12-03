//! `Array.prototype` subset for the native VM (M-JS3).
//!
//! Arrays are dense `Vec<Value>` arenas (`Heap::alloc_array`). The methods here
//! read and mutate that backing storage directly; none of them needs to call a
//! JavaScript callback, so they can run entirely inside `call_native` without a
//! nested VM frame. Methods that need callbacks (`map`, `filter`, `forEach`,
//! `reduce`) are deliberately out of scope until the VM supports reentrant calls.

use super::heap::Heap;
use super::value::Value;

/// Native function id for an array method name, including the pre-existing
/// `push` (id 10). `exec_get_prop` uses this before the inline cache so method
/// lookups never get confused with ordinary named slots.
pub(super) fn array_method(name: &str) -> Option<u16> {
    match name {
        "push" => Some(10),
        "pop" => Some(28),
        "shift" => Some(29),
        "join" => Some(30),
        "indexOf" => Some(31),
        "includes" => Some(32),
        "slice" => Some(33),
        "reverse" => Some(34),
        "concat" => Some(35),
        "toString" => Some(36),
        _ => None,
    }
}

/// `ToString` for an array element: ES `Array.prototype.join` turns `null` and
/// `undefined` into empty strings, unlike the generic `Value::format`.
fn join_part(value: Value, heap: &Heap) -> String {
    match value {
        Value::Undefined | Value::Null => String::new(),
        other => other.format(heap),
    }
}

fn resolve_index(value: i32, len: usize) -> usize {
    if value < 0 {
        (len as i64 + i64::from(value)).max(0) as usize
    } else {
        (value as usize).min(len)
    }
}

pub(super) fn array_builtin(id: u16, this_val: Value, args: &[Value], heap: &mut Heap) -> Value {
    let Value::Obj(oid) = this_val else {
        return Value::Undefined;
    };
    if heap.array_elements(oid).is_none() {
        return Value::Undefined;
    }

    match id {
        // Array.prototype.pop
        28 => {
            let obj = heap.object_mut(oid).expect("array");
            obj.array_elements
                .as_mut()
                .and_then(Vec::pop)
                .unwrap_or(Value::Undefined)
        }
        // Array.prototype.shift
        29 => {
            let obj = heap.object_mut(oid).expect("array");
            let elems = obj.array_elements.as_mut().expect("array elements");
            if elems.is_empty() {
                Value::Undefined
            } else {
                elems.remove(0)
            }
        }
        // Array.prototype.join / toString
        30 | 36 => {
            let separator = if id == 30 {
                args.first().map_or_else(
                    || ",".to_owned(),
                    |v| match v {
                        Value::Undefined | Value::Null => ",".to_owned(),
                        other => other.format(heap),
                    },
                )
            } else {
                ",".to_owned()
            };
            let joined = heap
                .array_elements(oid)
                .expect("array elements")
                .iter()
                .map(|&v| join_part(v, heap))
                .collect::<Vec<_>>()
                .join(&separator);
            Value::Str(heap.intern(&joined))
        }
        // Array.prototype.indexOf
        31 => {
            let needle = args.first().copied().unwrap_or(Value::Undefined);
            heap.array_elements(oid)
                .expect("array elements")
                .iter()
                .position(|&v| v.strict_eq(needle))
                .map_or(Value::Int(-1), |i| Value::Int(i as i32))
        }
        // Array.prototype.includes
        32 => {
            let needle = args.first().copied().unwrap_or(Value::Undefined);
            Value::Bool(
                heap.array_elements(oid)
                    .expect("array elements")
                    .iter()
                    .any(|&v| v.strict_eq(needle)),
            )
        }
        // Array.prototype.slice: negative indices count from the end.
        33 => {
            let start = args.first().map_or(0, |v| v.to_i32(heap));
            let end = args.get(1).map(|v| v.to_i32(heap));
            let copied = {
                let elems = heap.array_elements(oid).expect("array elements");
                let len = elems.len();
                let start = resolve_index(start, len);
                let end = end.map_or(len, |v| resolve_index(v, len));
                if end > start {
                    elems[start..end].to_vec()
                } else {
                    Vec::new()
                }
            };
            Value::Obj(heap.alloc_array(copied))
        }
        // Array.prototype.reverse, in place.
        34 => {
            let obj = heap.object_mut(oid).expect("array");
            obj.array_elements
                .as_mut()
                .expect("array elements")
                .reverse();
            this_val
        }
        // Array.prototype.concat: spread array arguments, append other values.
        35 => {
            let mut copied = heap.array_elements(oid).expect("array elements").to_vec();
            for &arg in args {
                match arg {
                    Value::Obj(other) => {
                        if let Some(elems) = heap.array_elements(other) {
                            copied.extend_from_slice(elems);
                        } else {
                            copied.push(arg);
                        }
                    }
                    other => copied.push(other),
                }
            }
            Value::Obj(heap.alloc_array(copied))
        }
        _ => Value::Undefined,
    }
}
