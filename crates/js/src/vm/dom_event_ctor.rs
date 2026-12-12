//! `Event` construction and legacy `initEvent` for the native VM
//! (split from `dom_events` for the per-file size cap).

use std::sync::{Arc, Mutex, PoisonError};

use super::Vm;
use super::bytecode::Op;
use super::bytecode_chunk::Chunk;
use super::dom_host_state::{NativeHostState, prop_by_name};
use super::heap::Heap;
use super::value::{ChunkId, ObjId, Value};

pub(super) fn event_constructor(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
) -> Value {
    let Value::Obj(obj) = this_val else {
        return Value::Undefined;
    };
    // DOM §2.2: `type` is a required argument (Event and all subclasses).
    if matches!(args.first(), None | Some(Value::Undefined)) {
        super::dom_interfaces::throw_named(
            vm,
            "TypeError",
            "Failed to construct 'Event': 1 argument required, but only 0 present.",
        );
        return Value::Undefined;
    }
    let event_type = args
        .first()
        .map_or_else(String::new, |value| value.format(&vm.heap));
    let init = match args.get(1).copied() {
        Some(Value::Obj(init)) => Some(init),
        _ => None,
    };
    let field = |heap: &mut Heap, name: &str| {
        init.and_then(|init| prop_by_name(init, name, heap))
            .unwrap_or(Value::Undefined)
    };
    let bubbles = field(&mut vm.heap, "bubbles").to_bool(&vm.heap);
    let cancelable = field(&mut vm.heap, "cancelable").to_bool(&vm.heap);
    let composed = field(&mut vm.heap, "composed").to_bool(&vm.heap);
    let type_id = vm.heap.intern(&event_type);
    let now_ms = state.lock().unwrap_or_else(PoisonError::into_inner).now_ms as f64;
    for (name, value) in [
        ("type", Value::Str(type_id)),
        ("bubbles", Value::Bool(bubbles)),
        ("cancelable", Value::Bool(cancelable)),
        ("composed", Value::Bool(composed)),
        ("defaultPrevented", Value::Bool(false)),
        ("eventPhase", Value::Int(0)),
        ("__megi_event", Value::Bool(true)),
        ("timeStamp", Value::from_f64(now_ms)),
        ("target", Value::Null),
        ("currentTarget", Value::Null),
    ] {
        let key = vm.heap.intern(name);
        vm.heap.set_prop(obj, key, value);
    }
    // WebIDL read-only attributes: JS assignment is ignored afterwards
    // (internal Rust updates via `heap.set_prop` still land).
    for name in [
        "type",
        "bubbles",
        "cancelable",
        "composed",
        "defaultPrevented",
        "eventPhase",
        "timeStamp",
        "target",
        "currentTarget",
    ] {
        let key = vm.heap.intern(name);
        vm.heap.mark_immutable(obj, key);
    }
    // Subclass init fields (KeyboardEvent.key, InputEvent.data, ...):
    // copy any recognised dictionary members present on the init object.
    if let Some(init_obj) = init {
        for name in [
            "key",
            "code",
            "ctrlKey",
            "shiftKey",
            "altKey",
            "metaKey",
            "repeat",
            "data",
            "inputType",
            "relatedTarget",
            "animationName",
            "elapsedTime",
            "propertyName",
            "pseudoElement",
            "detail",
            "origin",
            "lastEventId",
            "source",
            "loaded",
            "total",
            "lengthComputable",
        ] {
            if let Some(value) = prop_by_name(init_obj, name, &vm.heap) {
                let key = vm.heap.intern(name);
                vm.heap.set_prop(obj, key, value);
            }
        }
    }
    Value::Undefined
}

/// `Event.prototype.initEvent(type, bubbles, cancelable)` (DOM §2.2,
/// legacy): reinitializes the event's type/bubbles/cancelable and clears
/// the canceled flag.
pub(super) fn init_event(vm: &mut Vm, this_val: Value, args: &[Value]) -> Value {
    let Value::Obj(ev) = this_val else {
        return Value::Undefined;
    };
    let ty = args
        .first()
        .map_or_else(String::new, |v| v.format(&vm.heap));
    let bubbles = args.get(1).is_some_and(|v| v.to_bool(&vm.heap));
    let cancelable = args.get(2).is_some_and(|v| v.to_bool(&vm.heap));
    let type_id = vm.heap.intern(&ty);
    for (name, value) in [
        ("type", Value::Str(type_id)),
        ("bubbles", Value::Bool(bubbles)),
        ("cancelable", Value::Bool(cancelable)),
        ("defaultPrevented", Value::Bool(false)),
        ("target", Value::Null),
        ("currentTarget", Value::Null),
    ] {
        let key = vm.heap.intern(name);
        vm.heap.set_prop(ev, key, value);
    }
    Value::Undefined
}

/// Whether `ev` may be dispatched: a genuine event (internal marker) or,
/// for legacy plain-object dispatches, an object with a non-empty string
/// `type` (the Boa-era dispatch path accepted those; `{}` still rejects).
pub(super) fn is_dispatchable_object(vm: &mut Vm, ev: ObjId) -> bool {
    if is_event_object(vm, ev) {
        return true;
    }
    matches!(
        prop_by_name(ev, "type", &vm.heap),
        Some(Value::Str(sid)) if !vm.heap.get_units(sid).is_empty()
    )
}

/// Whether `ev` is a genuine event object (internal marker set by the
/// Event constructor): `dispatchEvent` rejects anything else.
pub(super) fn is_event_object(vm: &mut Vm, ev: ObjId) -> bool {
    let key = vm.heap.intern("__megi_event");
    vm.heap
        .get_prop(ev, key)
        .is_some_and(|(v, _)| v.to_bool(&vm.heap))
}

/// Builds the constructor body: dispatch to `native` with the interface tag.
pub(super) fn interface_body(heap: &mut Heap, ctor: Option<(u16, Option<&str>)>) -> ChunkId {
    let mut chunk = Chunk::default();
    let mut num_regs = 3_u16;
    if let Some((id, tag)) = ctor {
        if let Some(tag) = tag {
            let idx = chunk.add_const(Value::NativeFunc(id));
            chunk.emit(Op::LoadConst { dst: 1, idx });
            chunk.emit(Op::LoadThis(0));
            let sid = heap.intern(tag);
            let tag_idx = chunk.add_const(Value::Str(sid));
            chunk.emit(Op::LoadConst {
                dst: 2,
                idx: tag_idx,
            });
            chunk.emit(Op::Call {
                dst: 0,
                callee: 1,
                this_reg: 0,
                arg_start: 2,
                arg_count: 1,
            });
        } else {
            // Pass-through constructors (Event): forward the caller's first
            // two argument registers verbatim. They land at regs 0..1 (the
            // interface function declares no params, so anything beyond the
            // allocated frame reads back as undefined), and `this` must be
            // staged in a scratch register instead of clobbering arg0.
            chunk.emit(Op::Move { dst: 3, src: 0 });
            chunk.emit(Op::Move { dst: 4, src: 1 });
            chunk.emit(Op::LoadThis(5));
            let idx = chunk.add_const(Value::NativeFunc(id));
            chunk.emit(Op::LoadConst { dst: 6, idx });
            chunk.emit(Op::Call {
                dst: 0,
                callee: 6,
                this_reg: 5,
                arg_start: 3,
                arg_count: 2,
            });
            num_regs = 7;
        }
    } else {
        chunk.emit(Op::LoadUndef(0));
    }
    chunk.emit(Op::Return(0));
    chunk.num_regs = num_regs;
    heap.alloc_chunk(chunk)
}
