//! Minimal `Set` collection for the native VM (M-JS3).
//!
//! The VM parser does not yet support `new`, so `Set(iterable)` is exposed as
//! a callable factory. A Set is an object with an opaque `__items` array and
//! three native methods. Equality uses `Value::strict_eq`, matching the
//! SameValueZero behaviour for the primitive values the VM can represent.

use super::heap::Heap;
use super::value::Value;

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

fn items(this_val: Value, heap: &Heap) -> Option<super::value::ObjId> {
    match property(this_val, "__items", heap)? {
        Value::Obj(id) => Some(id),
        _ => None,
    }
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
