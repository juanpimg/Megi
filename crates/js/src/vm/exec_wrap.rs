//! Primitive wrapper construction for `Object(primitive)` and
//! `new Number/String/Boolean` (ECMA-262 §20.4.3, §21.2.3). Split from
//! `exec_construct` for the per-file size cap.

use super::heap::Heap;
use super::value::Value;

/// Boxes a primitive the way `new Number/String/Boolean` and
/// `Object(primitive)` do (§20.4.3): a wrapper holding `value`, with
/// `valueOf` (515) and `toString` (516) natives reading it back.
pub(super) fn wrap_primitive(heap: &mut Heap, value: Value) -> Value {
    let wrapper = heap.alloc_object(None);
    let key = heap.intern("value");
    heap.set_prop(wrapper, key, value);
    let value_of_key = heap.intern("valueOf");
    heap.set_prop(wrapper, value_of_key, Value::NativeFunc(515));
    let to_string_key = heap.intern("toString");
    heap.set_prop(wrapper, to_string_key, Value::NativeFunc(516));
    for (name, mid) in [
        ("toFixed", 640_u16),
        ("toPrecision", 641),
        ("toExponential", 642),
    ] {
        let key = heap.intern(name);
        heap.set_prop(wrapper, key, Value::NativeFunc(mid));
    }
    Value::Obj(wrapper)
}
