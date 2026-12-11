//! `RegExp` constructor and `test`/`exec` dispatch (ids 108-110) for the
//! native VM, including ECMA-262 §22.2.7 `lastIndex` semantics for the
//! `g`/`y` flags. Split from `exec_regexp` for the per-file size cap.

use super::exec_regexp::{find, match_array};
use super::heap::Heap;
use super::value::Value;

/// WTF-16 units of a value: interned strings keep lone surrogates,
/// everything else goes through its formatted text.
fn value_units(heap: &Heap, value: Value) -> Vec<u16> {
    match value {
        Value::Str(id) => heap.get_units(id).to_vec(),
        other => other.format(heap).encode_utf16().collect(),
    }
}

fn property(this_val: Value, name: &str, heap: &Heap) -> Option<Value> {
    let Value::Obj(id) = this_val else {
        return None;
    };
    let obj = heap.object(id)?;
    for (&key, &slot) in &heap.shape(obj.shape).props {
        if heap.get_str(key) == name {
            return obj.slots.get(slot as usize).copied();
        }
    }
    None
}

/// Dispatches ids 108 (`RegExp`), 109 (`test`) and 110 (`exec`).
pub(super) fn regexp_builtin(id: u16, this_val: Value, args: &[Value], heap: &mut Heap) -> Value {
    match id {
        108 => {
            let pattern_units = args
                .first()
                .map_or_else(Vec::new, |v| value_units(heap, *v));
            let flags = args.get(1).map_or_else(String::new, |v| v.format(heap));
            let obj = heap.alloc_object(None);
            let key = heap.intern("__pattern");
            let pattern_id = heap.intern_units(&pattern_units);
            heap.set_prop(obj, key, Value::Str(pattern_id));
            let key = heap.intern("__flags");
            let flags_id = heap.intern(&flags);
            heap.set_prop(obj, key, Value::Str(flags_id));
            let key = heap.intern("lastIndex");
            heap.set_prop(obj, key, Value::Int(0));
            let key = heap.intern("test");
            heap.set_prop(obj, key, Value::NativeFunc(109));
            let key = heap.intern("exec");
            heap.set_prop(obj, key, Value::NativeFunc(110));
            Value::Obj(obj)
        }
        109 | 110 => {
            let Some(pattern_value) = property(this_val, "__pattern", heap) else {
                return Value::Undefined;
            };
            let pattern_units = value_units(heap, pattern_value);
            let Value::Obj(obj_id) = this_val else {
                return Value::Undefined;
            };
            let flags_text =
                property(this_val, "__flags", heap).map_or_else(String::new, |v| v.format(heap));
            let subject_units = args
                .first()
                .map_or_else(Vec::new, |v| value_units(heap, *v));
            // ECMA-262 §22.2.7.1: only `g`/`y` consult and update
            // `lastIndex`; other patterns leave the property untouched.
            let use_last_index = flags_text.contains('g') || flags_text.contains('y');
            let failure = |heap: &mut Heap| {
                if use_last_index {
                    let key = heap.intern("lastIndex");
                    heap.set_prop(obj_id, key, Value::Int(0));
                }
                if id == 109 {
                    Value::Bool(false)
                } else {
                    Value::Null
                }
            };
            let mut start_at = 0usize;
            if use_last_index {
                let raw = property(this_val, "lastIndex", heap).map_or(0.0, |v| v.to_f64(heap));
                start_at = if raw.is_nan() || raw <= 0.0 {
                    0
                } else {
                    raw.trunc() as usize
                };
                if start_at > subject_units.len() {
                    return failure(heap);
                }
            }
            match find(
                &pattern_units,
                &flags_text,
                &subject_units,
                start_at,
                flags_text.contains('y'),
            ) {
                Some(matched) => {
                    if use_last_index {
                        let key = heap.intern("lastIndex");
                        heap.set_prop(
                            obj_id,
                            key,
                            Value::Int(matched.end.min(i32::MAX as usize) as i32),
                        );
                    }
                    if id == 109 {
                        Value::Bool(true)
                    } else {
                        match_array(heap, &subject_units, &matched)
                    }
                }
                None => failure(heap),
            }
        }
        _ => Value::Undefined,
    }
}
