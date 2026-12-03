//! `Object.assign` for the native VM (M-JS3).
//!
//! Copies enumerable own properties from each source object into the target
//! in source order. Values are read before any write so a target that is also
//! a source cannot invalidate the shape iteration mid-copy.

use super::heap::Heap;
use super::value::{ObjId, StrId, Value};

/// Dispatches ids 39 (`assign`), 116 (`fromEntries`) and 117 (`entries`).
pub(super) fn object_builtin(id: u16, _this_val: Value, args: &[Value], heap: &mut Heap) -> Value {
    match id {
        116 => {
            let obj = heap.alloc_object(None);
            let pairs: Vec<(String, Value)> = if let Some(Value::Obj(entries)) =
                args.first().copied()
                && let Some(values) = heap.array_elements(entries)
            {
                values
                    .iter()
                    .filter_map(|entry| {
                        let Value::Obj(pair) = entry else { return None };
                        let pair_values = heap.array_elements(*pair)?;
                        if pair_values.len() < 2 {
                            return None;
                        }
                        Some((pair_values[0].format(heap), pair_values[1]))
                    })
                    .collect()
            } else {
                Vec::new()
            };
            for (key, value) in pairs {
                let key_id = heap.intern(&key);
                heap.set_prop(obj, key_id, value);
            }
            return Value::Obj(obj);
        }
        124 => {
            let Some(Value::Obj(source)) = args.first().copied() else {
                return Value::Bool(false);
            };
            let Some(key) = args.get(1).map(|v| v.format(heap)) else {
                return Value::Bool(false);
            };
            let found = own_properties(source, heap)
                .iter()
                .any(|(id, _)| heap.get_str(*id) == key);
            return Value::Bool(found);
        }
        118 => {
            let Some(Value::Obj(source)) = args.first().copied() else {
                return Value::Undefined;
            };
            let values: Vec<Value> = own_properties(source, heap)
                .into_iter()
                .map(|(_, value)| value)
                .collect();
            return Value::Obj(heap.alloc_array(values));
        }
        117 => {
            let Some(Value::Obj(source)) = args.first().copied() else {
                return Value::Undefined;
            };
            let props = own_properties(source, heap);
            let mut pairs = Vec::with_capacity(props.len());
            for (key, value) in props {
                let key_text = heap.get_str(key).to_owned();
                let key_id = heap.intern(&key_text);
                pairs.push(Value::Obj(
                    heap.alloc_array(vec![Value::Str(key_id), value]),
                ));
            }
            return Value::Obj(heap.alloc_array(pairs));
        }
        _ => {}
    }
    if id != 39 {
        return Value::Undefined;
    }
    let Some(Value::Obj(target)) = args.first().copied() else {
        return Value::Undefined;
    };
    for source in &args[1..] {
        let Value::Obj(source_id) = source else {
            continue;
        };
        for (key, value) in own_properties(*source_id, heap) {
            heap.set_prop(target, key, value);
        }
    }
    Value::Obj(target)
}

fn own_properties(id: ObjId, heap: &Heap) -> Vec<(StrId, Value)> {
    let Some(obj) = heap.object(id) else {
        return Vec::new();
    };
    let shape = heap.shape(obj.shape);
    shape
        .props
        .iter()
        .filter_map(|(&key, &slot)| {
            obj.slots
                .get(slot as usize)
                .copied()
                .map(|value| (key, value))
        })
        .collect()
}
