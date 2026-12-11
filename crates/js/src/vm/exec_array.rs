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
        "map" => Some(48),
        "filter" => Some(49),
        "forEach" => Some(50),
        "reduce" => Some(51),
        "reduceRight" => Some(123),
        "every" => Some(77),
        "some" => Some(78),
        "find" => Some(79),
        "findIndex" => Some(80),
        "flat" => Some(119),
        "fill" => Some(120),
        "unshift" => Some(121),
        "lastIndexOf" => Some(122),
        "sort" => Some(107),
        // `Object.prototype.hasOwnProperty`, reachable when the receiver is an
        // array. Id 37 is `JSON.parse`'s native id: `array_builtin` only acts
        // on it for array receivers, and `JSON.parse` is never invoked with an
        // array as `this`.
        "hasOwnProperty" => Some(37),
        _ => None,
    }
}

/// `ToString` for an array element: ES `Array.prototype.join` turns `null` and
/// `undefined` into empty strings, unlike the generic `Value::format`.
fn join_part_units(value: Value, heap: &Heap) -> Vec<u16> {
    match value {
        Value::Undefined | Value::Null => Vec::new(),
        other => other.format_units(heap),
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
            let separator: Vec<u16> = if id == 30 {
                match args.first().copied() {
                    None | Some(Value::Undefined | Value::Null) => vec![44],
                    Some(Value::Str(sid)) => heap.get_units(sid).to_vec(),
                    Some(other) => other.format_units(heap),
                }
            } else {
                vec![44]
            };
            let parts: Vec<Vec<u16>> = heap
                .array_elements(oid)
                .expect("array elements")
                .iter()
                .map(|&v| join_part_units(v, heap))
                .collect();
            let mut joined: Vec<u16> = Vec::new();
            for (i, part) in parts.iter().enumerate() {
                if i > 0 {
                    joined.extend_from_slice(&separator);
                }
                joined.extend_from_slice(part);
            }
            Value::Str(heap.intern_units(&joined))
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
        // Array.prototype.flat with a single-level depth (the common case).
        119 => {
            let mut out = Vec::new();
            if let Value::Obj(id) = this_val
                && let Some(values) = heap.array_elements(id)
            {
                for value in values.iter().copied() {
                    if let Value::Obj(inner) = value
                        && let Some(nested) = heap.array_elements(inner)
                    {
                        out.extend(nested.iter().copied());
                    } else {
                        out.push(value);
                    }
                }
            }
            Value::Obj(heap.alloc_array(out))
        }
        120 => {
            let fill = args.first().copied().unwrap_or(Value::Undefined);
            if let Value::Obj(id) = this_val
                && let Some(values) = heap.object_mut(id)
                && let Some(elements) = values.array_elements.as_mut()
            {
                for value in elements.iter_mut() {
                    *value = fill;
                }
            }
            this_val
        }
        121 => {
            let Value::Obj(id) = this_val else {
                return Value::Undefined;
            };
            let mut values = heap.array_elements(id).unwrap_or(&[]).to_vec();
            for (offset, value) in args.iter().copied().enumerate() {
                values.insert(offset, value);
            }
            let len = values.len() as i32;
            if let Some(obj) = heap.object_mut(id) {
                obj.array_elements = Some(values);
            }
            Value::Int(len)
        }
        122 => {
            let needle = args.first().copied().unwrap_or(Value::Undefined);
            let found = match this_val {
                Value::Obj(id) => heap
                    .array_elements(id)
                    .and_then(|values| values.iter().rposition(|v| v.strict_eq(needle))),
                _ => None,
            };
            Value::Int(found.map_or(-1, |i| i as i32))
        }
        // Object.prototype.hasOwnProperty (§20.1.3.2) with an array receiver:
        // dense indices, `length` and named slots are own; the prototype chain
        // is not consulted.
        37 => {
            let key = args.first().copied().unwrap_or(Value::Undefined);
            let key_text = match key {
                Value::Str(sid) => heap.get_str(sid),
                other => other.format(heap),
            };
            let own = if key_text == "length" {
                true
            } else if let Ok(index) = key_text.parse::<u32>() {
                index.to_string() == key_text
                    && heap
                        .array_elements(oid)
                        .is_some_and(|elements| (index as usize) < elements.len())
            } else {
                let key_id = heap.intern(&key_text);
                heap.object(oid)
                    .is_some_and(|object| heap.shape(object.shape).props.contains_key(&key_id))
            };
            Value::Bool(own)
        }
        _ => Value::Undefined,
    }
}

/// Dispatches callback-taking array methods (ids 48–51). These need a `Vm`
/// reference because they call user functions synchronously via
/// [`crate::vm::Vm::call_callback`].
pub(super) fn array_callback_builtin(
    id: u16,
    this_val: Value,
    args: Vec<Value>,
    vm: &mut super::exec::Vm,
) -> Value {
    let Value::Obj(array_id) = this_val else {
        return Value::Undefined;
    };
    let elements: Vec<Value> = vm.heap.array_elements(array_id).unwrap_or(&[]).to_vec();
    let Some(&Value::Func(func)) = args.first() else {
        return Value::Undefined;
    };
    // ECMA-262 §22.1.3: map/filter/forEach bind the callback's `this` to
    // the optional thisArg (second argument); absent, it stays undefined.
    let callback_this = args.get(1).copied().unwrap_or(Value::Undefined);
    match id {
        48 => {
            let mut out = Vec::with_capacity(elements.len());
            for (index, value) in elements.into_iter().enumerate() {
                out.push(vm.call_callback_with_this(
                    func,
                    callback_this,
                    vec![value, Value::Int(index as i32), this_val],
                ));
            }
            Value::Obj(vm.heap.alloc_array(out))
        }
        49 => {
            let mut out = Vec::new();
            for (index, value) in elements.into_iter().enumerate() {
                let keep = vm.call_callback_with_this(
                    func,
                    callback_this,
                    vec![value, Value::Int(index as i32), this_val],
                );
                if keep.to_bool(&vm.heap) {
                    out.push(value);
                }
            }
            Value::Obj(vm.heap.alloc_array(out))
        }
        50 => {
            for (index, value) in elements.into_iter().enumerate() {
                vm.call_callback_with_this(
                    func,
                    callback_this,
                    vec![value, Value::Int(index as i32), this_val],
                );
            }
            Value::Undefined
        }
        51 => {
            let mut iter = elements.into_iter().enumerate();
            let mut acc = match args.get(1).copied() {
                Some(initial) => initial,
                None => {
                    let Some((_, first)) = iter.next() else {
                        return Value::Undefined;
                    };
                    first
                }
            };
            for (index, value) in iter {
                acc = vm.call_callback(func, vec![acc, value, Value::Int(index as i32), this_val]);
            }
            acc
        }
        123 => {
            let mut iter = elements.into_iter().enumerate().rev();
            let mut acc = match args.get(1).copied() {
                Some(initial) => initial,
                None => {
                    let Some((_, first)) = iter.next() else {
                        return Value::Undefined;
                    };
                    first
                }
            };
            for (index, value) in iter {
                acc = vm.call_callback(func, vec![acc, value, Value::Int(index as i32), this_val]);
            }
            acc
        }
        77 => Value::Bool(elements.iter().enumerate().all(|(index, &value)| {
            vm.call_callback(func, vec![value, Value::Int(index as i32), this_val])
                .to_bool(&vm.heap)
        })),
        78 => Value::Bool(elements.iter().enumerate().any(|(index, &value)| {
            vm.call_callback(func, vec![value, Value::Int(index as i32), this_val])
                .to_bool(&vm.heap)
        })),
        79 => {
            for (index, &value) in elements.iter().enumerate() {
                let keep = vm.call_callback(func, vec![value, Value::Int(index as i32), this_val]);
                if keep.to_bool(&vm.heap) {
                    return value;
                }
            }
            Value::Undefined
        }
        80 => {
            for (index, &value) in elements.iter().enumerate() {
                let keep = vm.call_callback(func, vec![value, Value::Int(index as i32), this_val]);
                if keep.to_bool(&vm.heap) {
                    return Value::Int(index as i32);
                }
            }
            Value::Int(-1)
        }

        _ => Value::Undefined,
    }
}
