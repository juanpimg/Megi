//! `Object.assign` for the native VM (M-JS3).
//!
//! Copies enumerable own properties from each source object into the target
//! in source order. Values are read before any write so a target that is also
//! a source cannot invalidate the shape iteration mid-copy.

use super::heap::Heap;
use super::value::{ObjId, StrId, Value};

/// Dispatches native id 39 (`Object.assign`).
pub(super) fn object_builtin(id: u16, _this_val: Value, args: &[Value], heap: &mut Heap) -> Value {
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
