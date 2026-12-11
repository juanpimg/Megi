//! JS-facing media bridge for the native VM: `__megi_media_*` and
//! `__megi_mse_*` native hooks consumed by `media_prelude.js`/`mse_prelude.js`
//! (ported from the Boa `runtime/media` bridge, same object shapes).

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Document, NodeId};

use super::Vm;
use super::dom_host_state::{ListenerTarget, NativeHostState, node_from, prop_by_name};
use super::dom_interfaces::{throw_named, wrap_node_in};
use super::dom_media::{MediaCommand, can_play_type_mime_with};
use super::heap::Heap;
use super::value::{ObjId, Value};

/// Installs the media/MSE native hook globals (ids 680..=695).
pub(super) fn install_media_hooks(heap: &mut Heap, global_obj: ObjId) {
    for (name, id) in [
        ("__megiRemoveSignalListeners", 1075_u16),
        ("__megi_media_can_play_type", 680_u16),
        ("__megi_media_snapshot", 681),
        ("__megi_media_play", 682),
        ("__megi_media_pause", 683),
        ("__megi_media_seek", 684),
        ("__megi_media_seeked", 685),
        ("__megi_media_set_num", 686),
        ("__megi_media_set_bool", 687),
        ("__megi_media_reset", 688),
        ("__megi_media_first_source", 689),
        ("__megi_mse_is_type_supported", 690),
        ("__megi_mse_inspect_segment", 691),
        ("__megi_mse_decode", 692),
        ("__megi_mse_attach", 693),
        ("__megi_mse_detach", 694),
        ("__megi_mse_remove", 695),
    ] {
        let key = heap.intern(name);
        heap.set_prop(global_obj, key, Value::NativeFunc(id));
    }
}

fn global_external() -> bool {
    #[cfg(feature = "native-vm")]
    {
        crate::native_vm_runtime::types::external_media_codecs()
    }
    #[cfg(not(feature = "native-vm"))]
    {
        false
    }
}

fn has_decode_provider(state: &Arc<Mutex<NativeHostState>>) -> bool {
    #[cfg(feature = "native-vm")]
    {
        state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .media_decode
            .is_some()
    }
    #[cfg(not(feature = "native-vm"))]
    {
        let _ = state;
        false
    }
}

pub(super) fn external_codecs(state: &Arc<Mutex<NativeHostState>>) -> bool {
    global_external() || has_decode_provider(state)
}

fn element_has_loop(doc: &Arc<Mutex<Document>>, node: NodeId) -> bool {
    let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
    guard
        .try_node(node)
        .and_then(|n| n.as_element())
        .is_some_and(|el| el.attributes.iter().any(|a| a.local_name == "loop"))
}

pub(super) fn set_prop(heap: &mut Heap, obj: ObjId, name: &str, value: Value) {
    let key = heap.intern(name);
    heap.set_prop(obj, key, value);
}

pub(super) fn set_str(heap: &mut Heap, obj: ObjId, name: &str, value: &str) {
    let val = heap.intern(value);
    set_prop(heap, obj, name, Value::Str(val));
}

fn snapshot_object(
    vm: &mut Vm,
    node: Option<NodeId>,
    has_loop: bool,
    state: &Arc<Mutex<NativeHostState>>,
) -> Value {
    let snap = {
        let st = state.lock().unwrap_or_else(PoisonError::into_inner);
        match node {
            Some(node) => st.media_store.snapshot(node, has_loop),
            None => super::dom_media::MediaSnapshot::idle(has_loop),
        }
    };
    let obj = vm.heap.alloc_object(None);
    set_str(&mut vm.heap, obj, "currentSrc", &snap.current_src);
    set_prop(
        &mut vm.heap,
        obj,
        "currentTime",
        Value::from_f64(snap.current_time),
    );
    set_prop(
        &mut vm.heap,
        obj,
        "duration",
        Value::from_f64(snap.duration),
    );
    set_prop(&mut vm.heap, obj, "paused", Value::Bool(snap.paused));
    set_prop(&mut vm.heap, obj, "ended", Value::Bool(snap.ended));
    set_prop(&mut vm.heap, obj, "seeking", Value::Bool(snap.seeking));
    set_prop(&mut vm.heap, obj, "volume", Value::from_f64(snap.volume));
    set_prop(&mut vm.heap, obj, "muted", Value::Bool(snap.muted));
    set_prop(
        &mut vm.heap,
        obj,
        "playbackRate",
        Value::from_f64(snap.playback_rate),
    );
    set_prop(&mut vm.heap, obj, "loop", Value::Bool(snap.loop_enabled));
    set_prop(
        &mut vm.heap,
        obj,
        "readyState",
        Value::Int(i32::from(snap.ready_state)),
    );
    set_prop(
        &mut vm.heap,
        obj,
        "networkState",
        Value::Int(i32::from(snap.network_state)),
    );
    set_prop(
        &mut vm.heap,
        obj,
        "videoWidth",
        Value::Int(snap.video_width as i32),
    );
    set_prop(
        &mut vm.heap,
        obj,
        "videoHeight",
        Value::Int(snap.video_height as i32),
    );
    set_prop(
        &mut vm.heap,
        obj,
        "errorCode",
        Value::Int(i32::from(snap.error_code)),
    );
    Value::Obj(obj)
}

fn apply_command(
    vm: &mut Vm,
    state: &Arc<Mutex<NativeHostState>>,
    node: NodeId,
    cmd: MediaCommand,
    range_error: bool,
) -> Value {
    let result = {
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        st.media_store.apply(node, cmd)
    };
    match result {
        Ok(transitioned) => Value::Bool(transitioned),
        Err(message) => {
            let name = if range_error {
                "RangeError"
            } else {
                "TypeError"
            };
            throw_named(vm, name, message);
            Value::Undefined
        }
    }
}

/// Extracts raw bytes from a BufferSource-shaped VM value (typed-array or
/// ArrayBuffer bytes, or a plain array of numbers).
/// Handles native ids `680..=695` (`__megi_media_*` / `__megi_mse_*` hooks).
pub(super) fn handle_media_api(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    vm: &mut Vm,
) -> Value {
    let arg_str = |i: usize| args.get(i).map_or_else(String::new, |v| v.format(&vm.heap));
    let node = node_from(this_val, &vm.heap);
    match id {
        680 => {
            let mime = arg_str(0);
            let answer = can_play_type_mime_with(&mime, external_codecs(state));
            Value::Str(vm.heap.intern(answer))
        }
        681 => {
            let has_loop = node.is_some_and(|n| element_has_loop(doc, n));
            snapshot_object(vm, node, has_loop, state)
        }
        682..=688 => {
            let Some(node) = node else {
                throw_named(
                    vm,
                    "TypeError",
                    "media method called on non-object receiver",
                );
                return Value::Undefined;
            };
            let now_ms = {
                let st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.now_ms
            };
            match id {
                682 => {
                    let has_loop = element_has_loop(doc, node);
                    apply_command(
                        vm,
                        state,
                        node,
                        MediaCommand::Play {
                            now_ms,
                            has_loop_attr: has_loop,
                        },
                        false,
                    )
                }
                683 => apply_command(vm, state, node, MediaCommand::Pause { now_ms }, false),
                684 => {
                    let Some(secs) = args.first().map(|v| v.to_f64(&vm.heap)) else {
                        throw_named(vm, "TypeError", "missing currentTime argument");
                        return Value::Undefined;
                    };
                    apply_command(
                        vm,
                        state,
                        node,
                        MediaCommand::Seek {
                            target_secs: secs,
                            now_ms,
                        },
                        false,
                    );
                    Value::Undefined
                }
                685 => {
                    apply_command(vm, state, node, MediaCommand::SeekComplete, false);
                    Value::Undefined
                }
                686 => {
                    let key = arg_str(0);
                    let val = args.get(1).map_or(0.0, |v| v.to_f64(&vm.heap));
                    let (cmd, range) = match key.as_str() {
                        "volume" => (MediaCommand::SetVolume(val), true),
                        "playbackRate" => (MediaCommand::SetPlaybackRate(val), false),
                        _ => return Value::Undefined,
                    };
                    apply_command(vm, state, node, cmd, range);
                    Value::Undefined
                }
                687 => {
                    let key = arg_str(0);
                    let val = args.get(1).is_some_and(|v| v.to_bool(&vm.heap));
                    let cmd = match key.as_str() {
                        "muted" => MediaCommand::SetMuted(val),
                        "loop" => MediaCommand::SetLoop(val),
                        _ => return Value::Undefined,
                    };
                    apply_command(vm, state, node, cmd, false);
                    Value::Undefined
                }
                _ => {
                    apply_command(vm, state, node, MediaCommand::ResetSource, false);
                    Value::Undefined
                }
            }
        }
        689 => {
            let Some(node) = node else {
                return Value::Str(vm.heap.intern(""));
            };
            let found = {
                let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
                let mut result = String::new();
                for child in guard.children_ids(node) {
                    let Some(el) = guard.try_node(child).and_then(|n| n.as_element()) else {
                        continue;
                    };
                    if !el.local_name.eq_ignore_ascii_case("source") {
                        continue;
                    }
                    let src = el.get_attribute("src").unwrap_or_default();
                    if src.is_empty() {
                        continue;
                    }
                    let mime = el.get_attribute("type").unwrap_or_default();
                    if mime.is_empty()
                        || !can_play_type_mime_with(&mime, external_codecs(state)).is_empty()
                    {
                        result = src.to_owned();
                        break;
                    }
                }
                result
            };
            Value::Str(vm.heap.intern(&found))
        }
        690..=695 => super::dom_mse_api::handle_mse_api(id, this_val, args, state, vm),
        _ => Value::Undefined,
    }
}

/// Advances media clocks to the virtual now and queues `timeupdate`/`ended`
/// listener callbacks. Returns how many callbacks were queued.
pub(super) fn advance_and_queue(
    vm: &mut Vm,
    doc: &Arc<Mutex<Document>>,
    state: &Arc<Mutex<NativeHostState>>,
) -> usize {
    let events = {
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        let now = st.now_ms;
        st.media_store.advance_clock(now)
    };
    if events.is_empty() {
        return 0;
    }
    let node_proto = {
        let st = state.lock().unwrap_or_else(PoisonError::into_inner);
        st.node_proto
    };
    let mut queued = 0_usize;
    for (node, ty) in events {
        let wrapper = {
            let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
            wrap_node_in(&guard, node, node_proto, &mut vm.heap)
        };
        let mut funcs = state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .listeners
            .get(&(ListenerTarget::Node(node), ty.to_owned()))
            .cloned()
            .unwrap_or_default();
        if let Value::Obj(object) = wrapper
            && let Some(Value::Func(handler)) = prop_by_name(object, &format!("on{ty}"), &vm.heap)
        {
            funcs.push(super::dom_host_state::ListenerEntry::new(handler, false));
        }
        if funcs.is_empty() {
            continue;
        }
        let ev = vm.heap.alloc_object(None);
        set_str(&mut vm.heap, ev, "type", ty);
        for entry in funcs {
            let this_val = entry.this_obj.map_or(wrapper, Value::Obj);
            vm.queue_callback(entry.func, this_val, vec![Value::Obj(ev)]);
            queued += 1;
        }
    }
    queued
}

/// `HTMLImageElement.naturalWidth`/`naturalHeight` getter value (WHATWG
/// HTML 4.8.4): the intrinsic size published by the host probe for this
/// node, or 0 when unloaded.
pub(super) fn img_natural_size(
    id: u16,
    this_val: Value,
    host_state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    vm: &mut Vm,
) -> Value {
    let size = node_from(this_val, &vm.heap).and_then(|nid| {
        let doc_guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
        let is_img = doc_guard
            .try_node(nid)
            .and_then(|n| n.as_element())
            .is_some_and(|el| el.namespace == megi_core::Namespace::Html && el.local_name == "img");
        if !is_img {
            return None;
        }
        let st = host_state.lock().unwrap_or_else(PoisonError::into_inner);
        st.image_sizes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&nid)
            .copied()
    });
    let width_id = super::dom_interface_api::ID_IMG_NATURAL_WIDTH_GET;
    let component: f32 = match (id == width_id, size) {
        (true, Some((w, _))) => w,
        (false, Some((_, h))) => h,
        _ => 0.0,
    };
    Value::Int(component.round().clamp(0.0, i32::MAX as f32) as i32)
}
