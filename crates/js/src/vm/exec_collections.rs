//! Minimal `Set` and `Map` collections for the native VM (M-JS3).
//!
//! The VM parser does not yet support `new`, so `Set(iterable)` is exposed as
//! a callable factory. A Set is an object with an opaque `__items` array and
//! three native methods. Equality uses `Value::strict_eq`, matching the
//! SameValueZero behaviour for the primitive values the VM can represent.

use super::heap::Heap;
use super::value::{ObjId, Value};

/// Reads a property from an object without interning the key again.
fn property(this_val: Value, name: &str, heap: &Heap) -> Option<Value> {
    let Value::Obj(id) = this_val else {
        return None;
    };
    let obj = heap.object(id)?;
    let shape = heap.shape(obj.shape);
    for (&key, &slot) in &shape.props {
        if heap.get_str(key) == name {
            return obj.slots.get(slot as usize).copied();
        }
    }
    None
}

fn named_items(this_val: Value, name: &str, heap: &Heap) -> Option<ObjId> {
    match property(this_val, name, heap)? {
        Value::Obj(id) => Some(id),
        _ => None,
    }
}

fn items(this_val: Value, heap: &Heap) -> Option<ObjId> {
    named_items(this_val, "__items", heap)
}

/// Dispatches ids 81 (`Set`), 82 (`has`), 83 (`add`) and 84 (`size`).
pub(super) fn set_builtin(id: u16, this_val: Value, args: &[Value], heap: &mut Heap) -> Value {
    match id {
        81 => {
            let mut unique: Vec<Value> = Vec::new();
            if let Some(Value::Obj(source)) = args.first().copied()
                && let Some(values) = heap.array_elements(source)
            {
                for value in values.iter().copied() {
                    if !unique.iter().any(|existing| existing.strict_eq(value)) {
                        unique.push(value);
                    }
                }
            }
            let array = heap.alloc_array(unique);
            let obj = heap.alloc_object(None);
            let items_key = heap.intern("__items");
            let has_key = heap.intern("has");
            let add_key = heap.intern("add");
            let size_key = heap.intern("size");
            heap.set_prop(obj, items_key, Value::Obj(array));
            heap.set_prop(obj, has_key, Value::NativeFunc(82));
            heap.set_prop(obj, add_key, Value::NativeFunc(83));
            heap.set_prop(obj, size_key, Value::NativeFunc(84));
            Value::Obj(obj)
        }
        82 => {
            let Some(value) = args.first().copied() else {
                return Value::Bool(false);
            };
            let found = items(this_val, heap)
                .and_then(|id| heap.array_elements(id))
                .is_some_and(|values| values.iter().any(|existing| existing.strict_eq(value)));
            Value::Bool(found)
        }
        83 => {
            let Some(value) = args.first().copied() else {
                return this_val;
            };
            if let Some(id) = items(this_val, heap) {
                let duplicate = heap
                    .array_elements(id)
                    .is_some_and(|values| values.iter().any(|existing| existing.strict_eq(value)));
                if !duplicate
                    && let Some(obj) = heap.object_mut(id)
                    && let Some(values) = obj.array_elements.as_mut()
                {
                    values.push(value);
                }
            }
            this_val
        }
        84 => {
            let len = items(this_val, heap)
                .and_then(|id| heap.array_elements(id))
                .map_or(0, |values| values.len());
            Value::Int(len as i32)
        }
        _ => Value::Undefined,
    }
}

/// Dispatches ids 85 (`Map`), 86 (`get`), 87 (`set`), 88 (`has`) and 89 (`size`).
pub(super) fn map_builtin(id: u16, this_val: Value, args: &[Value], heap: &mut Heap) -> Value {
    match id {
        85 => {
            let mut pairs: Vec<(Value, Value)> = Vec::new();
            if let Some(Value::Obj(source)) = args.first().copied()
                && let Some(entries) = heap.array_elements(source)
            {
                for entry in entries.iter().copied() {
                    let Value::Obj(pair_id) = entry else { continue };
                    let Some(pair) = heap.array_elements(pair_id) else {
                        continue;
                    };
                    if pair.len() < 2 {
                        continue;
                    }
                    let (key, value) = (pair[0], pair[1]);
                    if let Some(existing) = pairs.iter_mut().find(|(k, _)| k.strict_eq(key)) {
                        existing.1 = value;
                    } else {
                        pairs.push((key, value));
                    }
                }
            }
            let mut array = Vec::with_capacity(pairs.len());
            for (key, value) in pairs {
                array.push(Value::Obj(heap.alloc_array(vec![key, value])));
            }
            let entries_id = heap.alloc_array(array);
            let obj = heap.alloc_object(None);
            let entries_key = heap.intern("__entries");
            let get_key = heap.intern("get");
            let set_key = heap.intern("set");
            let has_key = heap.intern("has");
            let size_key = heap.intern("size");
            heap.set_prop(obj, entries_key, Value::Obj(entries_id));
            heap.set_prop(obj, get_key, Value::NativeFunc(86));
            heap.set_prop(obj, set_key, Value::NativeFunc(87));
            heap.set_prop(obj, has_key, Value::NativeFunc(88));
            heap.set_prop(obj, size_key, Value::NativeFunc(89));
            Value::Obj(obj)
        }
        86 | 88 => {
            let Some(key) = args.first().copied() else {
                return if id == 86 {
                    Value::Undefined
                } else {
                    Value::Bool(false)
                };
            };
            let found = named_items(this_val, "__entries", heap)
                .and_then(|id| heap.array_elements(id))
                .and_then(|entries| {
                    entries.iter().find_map(|entry| match entry {
                        Value::Obj(pair_id) => heap.array_elements(*pair_id).and_then(|pair| {
                            pair.first()
                                .is_some_and(|k| k.strict_eq(key))
                                .then(|| pair.get(1).copied().unwrap_or(Value::Undefined))
                        }),
                        _ => None,
                    })
                });
            match id {
                86 => found.unwrap_or(Value::Undefined),
                _ => Value::Bool(found.is_some()),
            }
        }
        87 => {
            let (Some(key), Some(value)) = (args.first().copied(), args.get(1).copied()) else {
                return this_val;
            };
            if let Some(id) = named_items(this_val, "__entries", heap) {
                let existing = heap.array_elements(id).and_then(|entries| {
                    entries.iter().position(|entry| match entry {
                        Value::Obj(pair_id) => heap
                            .array_elements(*pair_id)
                            .is_some_and(|pair| pair.first().is_some_and(|k| k.strict_eq(key))),
                        _ => false,
                    })
                });
                let pair = heap.alloc_array(vec![key, value]);
                if let Some(pos) = existing
                    && let Some(obj) = heap.object_mut(id)
                    && let Some(entries) = obj.array_elements.as_mut()
                {
                    entries[pos] = Value::Obj(pair);
                } else if let Some(obj) = heap.object_mut(id)
                    && let Some(entries) = obj.array_elements.as_mut()
                {
                    entries.push(Value::Obj(pair));
                }
            }
            this_val
        }
        89 => {
            let len = named_items(this_val, "__entries", heap)
                .and_then(|id| heap.array_elements(id))
                .map_or(0, |entries| entries.len());
            Value::Int(len as i32)
        }
        _ => Value::Undefined,
    }
}

/// Dispatches ids 90 (`Error`), 91 (`TypeError`), 92 (`RangeError`) and
/// 93 (`Error.prototype.toString`).
pub(crate) fn error_builtin(id: u16, this_val: Value, args: &[Value], heap: &mut Heap) -> Value {
    match id {
        90..=92 | 261 => {
            let name = match id {
                90 => "Error",
                91 => "TypeError",
                92 => "RangeError",
                _ => "ReferenceError",
            };
            let obj = heap.alloc_object(None);
            let name_key = heap.intern("name");
            let message_key = heap.intern("message");
            let to_string_key = heap.intern("toString");
            let name_val = Value::Str(heap.intern(name));
            // ToString of a string primitive is itself (lossless); other
            // values format in units so lone surrogates survive.
            let message_val = match args.first().copied() {
                Some(Value::Str(sid)) => Value::Str(sid),
                Some(other) => Value::Str(heap.intern_units(&other.format_units(heap))),
                None => Value::Str(heap.intern("")),
            };
            heap.set_prop(obj, name_key, name_val);
            heap.set_prop(obj, message_key, message_val);
            heap.set_prop(obj, to_string_key, Value::NativeFunc(93));
            let constructor_key = heap.intern("constructor");
            heap.set_prop(obj, constructor_key, Value::NativeFunc(id));
            Value::Obj(obj)
        }
        93 => {
            let mut units: Vec<u16> = property(this_val, "name", heap).map_or_else(
                || "Error".encode_utf16().collect(),
                |v| v.format_units(heap),
            );
            units.extend([58, 32]);
            units.extend(
                property(this_val, "message", heap).map_or_else(Vec::new, |v| v.format_units(heap)),
            );
            Value::Str(heap.intern_units(&units))
        }
        _ => Value::Undefined,
    }
}
