//! `Object.assign` for the native VM (M-JS3).
//!
//! Copies enumerable own properties from each source object into the target
//! in source order. Values are read before any write so a target that is also
//! a source cannot invalidate the shape iteration mid-copy.

use super::heap::Heap;
use super::value::{Accessor, FuncId, ObjId, StrId, Value};

/// Dispatches ids 39 (`assign`), 116 (`fromEntries`) and 117 (`entries`).
pub(super) fn object_builtin(id: u16, _this_val: Value, args: &[Value], heap: &mut Heap) -> Value {
    match id {
        522 => {
            let a = args.first().copied().unwrap_or(Value::Undefined);
            let b = args.get(1).copied().unwrap_or(Value::Undefined);
            let same = if a.strict_eq(b) {
                let x = a.to_f64(heap);
                let y = b.to_f64(heap);
                x != 0.0 || y != 0.0 || x.is_sign_negative() == y.is_sign_negative()
            } else {
                a.to_f64(heap).is_nan() && b.to_f64(heap).is_nan()
            };
            return Value::Bool(same);
        }
        1210 => {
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
                let key_text = heap.get_str(key);
                let key_id = heap.intern(&key_text);
                pairs.push(Value::Obj(
                    heap.alloc_array(vec![Value::Str(key_id), value]),
                ));
            }
            return Value::Obj(heap.alloc_array(pairs));
        }
        1158 => {
            // Object.freeze (ECMA-262 §20.1.2.6): primitives are returned as-is.
            let value = args.first().copied().unwrap_or(Value::Undefined);
            if let Value::Obj(id) = value {
                heap.freeze_object(id);
            }
            return value;
        }
        1159 => {
            // Object.isFrozen (ECMA-262 §20.1.2.12): non-objects are frozen
            // by definition; objects report whether they were frozen.
            return Value::Bool(match args.first().copied() {
                Some(Value::Obj(id)) => heap.is_frozen(id),
                _ => true,
            });
        }
        1209 => {
            // Object.prototype.isPrototypeOf (ECMA-262 §20.1.3.4).
            let Value::Obj(prototype) = _this_val else {
                return Value::Bool(false);
            };
            let Some(Value::Obj(mut current)) = args.first().copied() else {
                return Value::Bool(false);
            };
            loop {
                if current == prototype {
                    return Value::Bool(true);
                }
                let Some(next) = heap.object(current).and_then(|object| object.proto) else {
                    return Value::Bool(false);
                };
                if next == current {
                    return Value::Bool(false);
                }
                current = next;
            }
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

/// Installs `Object.create`, `Object.getPrototypeOf`, and `Object.setPrototypeOf`.
pub(super) fn install_proto_builtins(heap: &mut Heap, global_obj: ObjId) {
    let obj_key = heap.intern("Object");
    let Some((Value::Obj(obj_ctor), _)) = heap.get_prop(global_obj, obj_key) else {
        return;
    };
    let function_key = heap.intern("Function");
    if let Some((Value::Obj(function_ctor), _)) = heap.get_prop(global_obj, function_key) {
        let prototype_key = heap.intern("prototype");
        if let Some((Value::Obj(proto), _)) = heap.get_prop(function_ctor, prototype_key) {
            heap.function_proto = Some(proto);
        }
    }
    for (name, id) in [
        ("create", 203_u16),
        ("getPrototypeOf", 204),
        ("setPrototypeOf", 205),
        ("defineProperty", 206),
        ("defineProperties", 218),
    ] {
        let key = heap.intern(name);
        heap.set_prop(obj_ctor, key, Value::NativeFunc(id));
    }
}

/// Returns the own-properties object attached to a function, creating it on
/// first write (ECMA-262 §10.2.6: functions are ordinary objects).
pub(super) fn function_props(heap: &mut Heap, fid: FuncId) -> ObjId {
    if let Some(props) = heap.function(fid).and_then(|func| func.props) {
        return props;
    }
    let props = heap.alloc_object(None);
    if let Some(func) = heap.function_mut(fid) {
        func.props = Some(props);
    }
    props
}

/// Applies one property descriptor, installing an accessor when `get`/`set`
/// are present or a data value otherwise (ECMA-262 §6.2.4).
fn define_one(heap: &mut Heap, target: Value, key: StrId, did: ObjId) {
    let oid = match target {
        Value::Obj(oid) => oid,
        Value::Func(fid) => function_props(heap, fid),
        _ => return,
    };
    let enumerable_key = heap.intern("enumerable");
    let enumerable = heap
        .get_prop(did, enumerable_key)
        .map(|(value, _)| value.to_bool(heap))
        .unwrap_or(false);
    heap.set_enumerable(oid, key, enumerable);
    let get_key = heap.intern("get");
    let set_key = heap.intern("set");
    let val_key = heap.intern("value");
    let get_fn = heap
        .get_prop(did, get_key)
        .map(|(v, _)| v)
        .filter(|v| !matches!(v, Value::Undefined));
    let set_fn = heap
        .get_prop(did, set_key)
        .map(|(v, _)| v)
        .filter(|v| !matches!(v, Value::Undefined));
    if get_fn.is_some() || set_fn.is_some() {
        let aid = heap.alloc_accessor(Accessor {
            get: get_fn,
            set: set_fn,
        });
        heap.set_prop(oid, key, Value::Accessor(aid));
    } else {
        let val = heap
            .get_prop(did, val_key)
            .map_or(Value::Undefined, |(v, _)| v);
        heap.set_prop(oid, key, val);
    }
}

/// Dispatches `Object.create` (203), `Object.getPrototypeOf` (204), `Object.setPrototypeOf` (205).
pub(super) fn object_proto_builtin(id: u16, args: &[Value], heap: &mut Heap) -> Value {
    match id {
        203 => {
            let proto = match args.first().copied() {
                Some(Value::Obj(p)) => Some(p),
                _ => None,
            };
            Value::Obj(heap.alloc_object(proto))
        }
        204 => match args.first().copied() {
            Some(Value::Func(fid)) => {
                if let Some(super_id) = heap.function(fid).and_then(|f| f.super_ctor) {
                    Value::Func(super_id)
                } else {
                    heap.function_proto.map_or(Value::Null, Value::Obj)
                }
            }
            Some(Value::Obj(oid)) => heap
                .object(oid)
                .and_then(|o| o.proto)
                .map_or(Value::Null, Value::Obj),
            _ => Value::Null,
        },
        205 => match args.first().copied() {
            Some(Value::Func(fid)) => match args.get(1).copied() {
                Some(Value::Func(super_id)) => {
                    if let Some(f) = heap.function_mut(fid) {
                        f.super_ctor = Some(super_id);
                    }
                    Value::Func(fid)
                }
                Some(Value::Null) => {
                    if let Some(f) = heap.function_mut(fid) {
                        f.super_ctor = None;
                    }
                    Value::Func(fid)
                }
                Some(Value::Obj(_)) => Value::Func(fid),
                _ => Value::Undefined,
            },
            Some(Value::Obj(oid)) => {
                let new_proto = match args.get(1).copied() {
                    Some(Value::Obj(p)) => Some(p),
                    _ => None,
                };
                if let Some(obj) = heap.object_mut(oid) {
                    obj.proto = new_proto;
                }
                Value::Obj(oid)
            }
            _ => Value::Undefined,
        },
        206 => {
            let (Some(target), Some(key_val), Some(Value::Obj(did))) = (
                args.first().copied(),
                args.get(1).copied(),
                args.get(2).copied(),
            ) else {
                return args.first().copied().unwrap_or(Value::Undefined);
            };
            if !matches!(target, Value::Obj(_) | Value::Func(_)) {
                return target;
            }
            let key = heap.index_key(key_val);
            define_one(heap, target, key, did);
            target
        }
        218 => {
            // ECMA-262 §19.1.2.3: ToObject(Properties) then DefineProperties.
            let (Some(target), Some(Value::Obj(descriptors))) =
                (args.first().copied(), args.get(1).copied())
            else {
                return args.first().copied().unwrap_or(Value::Undefined);
            };
            if !matches!(target, Value::Obj(_) | Value::Func(_)) {
                return target;
            }
            for key in heap.enum_keys(descriptors) {
                let Some((Value::Obj(descriptor), _)) = heap.get_prop(descriptors, key) else {
                    continue;
                };
                define_one(heap, target, key, descriptor);
            }
            target
        }
        _ => Value::Undefined,
    }
}

pub(super) fn own_properties(id: ObjId, heap: &Heap) -> Vec<(StrId, Value)> {
    let Some(obj) = heap.object(id) else {
        return Vec::new();
    };
    let shape = heap.shape(obj.shape);
    shape
        .props
        .iter()
        .filter_map(|&(key, slot)| {
            obj.slots
                .get(slot as usize)
                .copied()
                .map(|value| (key, value))
        })
        .collect()
}
