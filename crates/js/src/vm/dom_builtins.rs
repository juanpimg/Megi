//! ECMAScript builtins the native VM needs for the WPT component fixtures.
//!
//! These are dispatched from `native_func_prop` (the property lives on a
//! built-in constructor) and implemented here as host natives so no engine
//! builtin table has to grow.

use super::Vm;
use super::heap::Heap;
use super::value::{ObjId, Value};

/// Native id for `Array.from` (ECMA-262 §23.1.2.1).
pub(super) const ID_ARRAY_FROM: u16 = 991;

/// Completes the `Array` namespace installed by the VM: `Array.from` and the
/// fact that `Array.prototype` is itself an Array exotic object
/// (ECMA-262 §23.1.3), so `Array.prototype.slice.call(...)` resolves.
pub(super) fn install_array_extras(heap: &mut Heap, global_obj: ObjId) {
    let array_key = heap.intern("Array");
    let Some((Value::Obj(array_obj), _)) = heap.get_prop(global_obj, array_key) else {
        return;
    };
    let from_key = heap.intern("from");
    heap.set_prop(array_obj, from_key, Value::NativeFunc(ID_ARRAY_FROM));
    let prototype_key = heap.intern("prototype");
    if let Some((Value::Obj(proto), _)) = heap.get_prop(array_obj, prototype_key)
        && let Some(object) = heap.object_mut(proto)
        && object.array_elements.is_none()
    {
        object.array_elements = Some(Vec::new());
    }
}

/// Dispatches the ids owned by this module.
pub(super) fn handle_builtin(id: u16, args: &[Value], vm: &mut Vm) -> Value {
    match id {
        ID_ARRAY_FROM => array_from(args, vm),
        _ => Value::Undefined,
    }
}

/// `Array.from(items[, mapfn])` for arrays, array-likes and strings.
fn array_from(args: &[Value], vm: &mut Vm) -> Value {
    let source = args.first().copied().unwrap_or(Value::Undefined);
    let mut items: Vec<Value> = Vec::new();
    match source {
        Value::Obj(obj) => {
            if let Some(elements) = vm.heap.array_elements(obj) {
                items.extend_from_slice(elements);
            } else {
                let len = length_of(obj, vm);
                for index in 0..len {
                    items.push(vm.heap.get_index(obj, Value::Int(index as i32)));
                }
            }
        }
        Value::Str(sid) => {
            let text = vm.heap.get_str(sid).to_owned();
            for ch in text.chars() {
                let mut buffer = [0_u8; 4];
                let piece = ch.encode_utf8(&mut buffer).to_owned();
                let id = vm.heap.intern(&piece);
                items.push(Value::Str(id));
            }
        }
        _ => {}
    }
    if let Some(Value::Func(func)) = args.get(1).copied() {
        for (index, item) in items.iter_mut().enumerate() {
            *item = vm.call_callback_with_this(
                func,
                Value::Undefined,
                vec![*item, Value::Int(index as i32)],
            );
        }
    }
    Value::Obj(vm.heap.alloc_array(items))
}

fn length_of(obj: ObjId, vm: &mut Vm) -> usize {
    let key = vm.heap.intern("length");
    vm.heap.get_prop(obj, key).map_or(0, |(value, _)| {
        let len = value.to_f64(&vm.heap);
        if len.is_finite() && len > 0.0 {
            len.min(1_000_000.0) as usize
        } else {
            0
        }
    })
}
