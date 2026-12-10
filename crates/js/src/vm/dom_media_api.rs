//! JS-facing media bridge for the native VM: `__megi_media_*` and
//! `__megi_mse_*` native hooks consumed by `media_prelude.js`/`mse_prelude.js`
//! (ported from the Boa `runtime/media` bridge, same object shapes).

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Document, NodeId};

use super::Vm;
use super::dom_host_state::{ListenerTarget, NativeHostState, node_from, prop_by_name};
use super::dom_interfaces::{throw_named, wrap_node_in};
use super::dom_media::{MediaCommand, can_play_type_mime_with, is_mse_type_supported};
use super::dom_mse_store::{DecodedView, MediaFrame, MseSourceData};
use super::heap::Heap;
use super::value::{ObjId, Value};

/// Installs the media/MSE native hook globals (ids 680..=695).
pub(super) fn install_media_hooks(heap: &mut Heap, global_obj: ObjId) {
    for (name, id) in [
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
    #[cfg(all(not(feature = "js"), feature = "native-vm"))]
    {
        crate::native_vm_runtime::types::external_media_codecs()
    }
    #[cfg(not(all(not(feature = "js"), feature = "native-vm")))]
    {
        false
    }
}

fn has_decode_provider(state: &Arc<Mutex<NativeHostState>>) -> bool {
    #[cfg(all(not(feature = "js"), feature = "native-vm"))]
    {
        state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .media_decode
            .is_some()
    }
    #[cfg(not(all(not(feature = "js"), feature = "native-vm")))]
    {
        let _ = state;
        false
    }
}

fn external_codecs(state: &Arc<Mutex<NativeHostState>>) -> bool {
    global_external() || has_decode_provider(state)
}

fn element_has_loop(doc: &Arc<Mutex<Document>>, node: NodeId) -> bool {
    let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
    guard
        .try_node(node)
        .and_then(|n| n.as_element())
        .is_some_and(|el| el.attributes.iter().any(|a| a.local_name == "loop"))
}

fn set_prop(heap: &mut Heap, obj: ObjId, name: &str, value: Value) {
    let key = heap.intern(name);
    heap.set_prop(obj, key, value);
}

fn set_str(heap: &mut Heap, obj: ObjId, name: &str, value: &str) {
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
fn buffer_bytes(value: Value, heap: &Heap) -> Option<Vec<u8>> {
    let Value::Obj(id) = value else {
        return None;
    };
    if let Some(bytes) = heap.object(id).and_then(|o| o.bytes.clone()) {
        return Some(bytes);
    }
    heap.array_elements(id)
        .map(|els| els.iter().map(|v| v.to_f64(heap) as u8).collect())
}

fn decode_with_provider(
    state: &Arc<Mutex<NativeHostState>>,
    bytes: &[u8],
    mime: &str,
) -> Option<Result<DecodedView, String>> {
    #[cfg(all(not(feature = "js"), feature = "native-vm"))]
    {
        let provider = {
            let st = state.lock().unwrap_or_else(PoisonError::into_inner);
            st.media_decode.clone()
        }?;
        Some(provider(bytes, mime).map(|view| {
            DecodedView {
                duration_secs: view.duration_secs,
                width: view.width,
                height: view.height,
                frames: view
                    .frames
                    .into_iter()
                    .map(|f| MediaFrame {
                        pts_secs: f.pts_secs,
                        width: f.width,
                        height: f.height,
                        rgba: f.rgba,
                    })
                    .collect(),
                sample_rate: view.sample_rate,
                channels: view.channels,
                pcm: view.pcm,
            }
        }))
    }
    #[cfg(not(all(not(feature = "js"), feature = "native-vm")))]
    {
        let _ = (state, bytes, mime);
        None
    }
}

fn decoded_view_object(vm: &mut Vm, view: &DecodedView) -> Value {
    let mut frame_values = Vec::with_capacity(view.frames.len());
    for frame in &view.frames {
        let fobj = vm.heap.alloc_object(None);
        set_prop(
            &mut vm.heap,
            fobj,
            "ptsSecs",
            Value::from_f64(frame.pts_secs),
        );
        set_prop(&mut vm.heap, fobj, "width", Value::Int(frame.width as i32));
        set_prop(
            &mut vm.heap,
            fobj,
            "height",
            Value::Int(frame.height as i32),
        );
        set_prop(
            &mut vm.heap,
            fobj,
            "byteLength",
            Value::Int(frame.rgba.len() as i32),
        );
        frame_values.push(Value::Obj(fobj));
    }
    let frames_array = vm.heap.alloc_array(frame_values);
    let out = vm.heap.alloc_object(None);
    set_prop(&mut vm.heap, out, "hasProvider", Value::Bool(true));
    set_prop(&mut vm.heap, out, "ok", Value::Bool(true));
    set_prop(
        &mut vm.heap,
        out,
        "durationSecs",
        Value::from_f64(view.duration_secs),
    );
    set_prop(&mut vm.heap, out, "width", Value::Int(view.width as i32));
    set_prop(&mut vm.heap, out, "height", Value::Int(view.height as i32));
    set_prop(
        &mut vm.heap,
        out,
        "sampleRate",
        Value::Int(view.sample_rate as i32),
    );
    set_prop(
        &mut vm.heap,
        out,
        "channels",
        Value::Int(i32::from(view.channels)),
    );
    set_prop(
        &mut vm.heap,
        out,
        "pcmLength",
        Value::Int(view.pcm.len() as i32),
    );
    set_prop(&mut vm.heap, out, "frames", Value::Obj(frames_array));
    Value::Obj(out)
}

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
                    let src = el.get_attribute("src").unwrap_or("");
                    if src.is_empty() {
                        continue;
                    }
                    let mime = el.get_attribute("type").unwrap_or("");
                    if mime.is_empty()
                        || !can_play_type_mime_with(mime, global_external()).is_empty()
                    {
                        result = src.to_owned();
                        break;
                    }
                }
                result
            };
            Value::Str(vm.heap.intern(&found))
        }
        690 => {
            let mime = arg_str(0);
            Value::Bool(is_mse_type_supported(&mime, external_codecs(state)))
        }
        691 => {
            let Some(bytes) = args.first().and_then(|v| buffer_bytes(*v, &vm.heap)) else {
                throw_named(vm, "TypeError", "appendBuffer source is not a BufferSource");
                return Value::Undefined;
            };
            let fallback_ts = args
                .get(1)
                .map(|v| v.to_f64(&vm.heap))
                .filter(|n| n.is_finite() && *n > 0.0)
                .map_or(1000, |n| n as u32);
            let info = super::dom_media_inspect::inspect_segment(&bytes, fallback_ts);
            let is_webm = bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]);
            let webm_tracks = is_webm && bytes.windows(4).any(|w| w == [0x16, 0x54, 0xAE, 0x6B]);
            let webm_cluster = is_webm && bytes.windows(4).any(|w| w == [0x1F, 0x43, 0xB6, 0x75]);
            let init_only = (info.has_init && !info.has_media) || (webm_tracks && !webm_cluster);
            let opt_f64 = |value: Option<f64>| match value {
                Some(v) => Value::from_f64(v),
                None => Value::Undefined,
            };
            let obj = vm.heap.alloc_object(None);
            set_prop(
                &mut vm.heap,
                obj,
                "valid",
                Value::Bool(info.has_boxes || is_webm || !bytes.is_empty()),
            );
            set_prop(&mut vm.heap, obj, "initOnly", Value::Bool(init_only));
            let v = opt_f64(info.init_duration);
            set_prop(&mut vm.heap, obj, "initDuration", v);
            let v = info
                .timescale
                .map_or(Value::Undefined, |t| Value::Int(t as i32));
            set_prop(&mut vm.heap, obj, "timescale", v);
            let v = opt_f64(info.seg_start);
            set_prop(&mut vm.heap, obj, "segmentStart", v);
            let v = opt_f64(info.seg_end);
            set_prop(&mut vm.heap, obj, "segmentEnd", v);
            set_prop(&mut vm.heap, obj, "encrypted", Value::Bool(info.encrypted));
            set_prop(
                &mut vm.heap,
                obj,
                "byteLength",
                Value::Int(bytes.len() as i32),
            );
            Value::Obj(obj)
        }
        692 => {
            let Some(bytes) = args.first().and_then(|v| buffer_bytes(*v, &vm.heap)) else {
                throw_named(vm, "TypeError", "decode source is not a BufferSource");
                return Value::Undefined;
            };
            let mime = arg_str(1);
            let element_node = args.get(2).and_then(|v| node_from(*v, &vm.heap));
            let offset_secs = args
                .get(3)
                .map(|v| v.to_f64(&vm.heap))
                .filter(|n| n.is_finite())
                .unwrap_or(0.0);
            let Some(decoded) = decode_with_provider(state, &bytes, &mime) else {
                let out = vm.heap.alloc_object(None);
                set_prop(&mut vm.heap, out, "hasProvider", Value::Bool(false));
                set_prop(&mut vm.heap, out, "ok", Value::Bool(false));
                return Value::Obj(out);
            };
            match decoded {
                Ok(view) => {
                    let js_out = decoded_view_object(vm, &view);
                    if let Some(node) = element_node {
                        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                        let src = st
                            .mse_store
                            .get(node)
                            .map_or_else(String::new, |d| d.current_src.clone());
                        st.mse_store.attach_decoded(node, &src, view, offset_secs);
                        if let Some(meta) = st.mse_store.metadata(node) {
                            st.media_store.seed_mse_metadata(node, meta);
                        }
                    }
                    js_out
                }
                Err(error) => {
                    let out = vm.heap.alloc_object(None);
                    set_prop(&mut vm.heap, out, "hasProvider", Value::Bool(true));
                    set_prop(&mut vm.heap, out, "ok", Value::Bool(false));
                    set_str(&mut vm.heap, out, "error", &error);
                    Value::Obj(out)
                }
            }
        }
        693 => {
            let target = args.first().and_then(|v| node_from(*v, &vm.heap));
            let Some(target) = target else {
                return Value::Bool(false);
            };
            let src = arg_str(1);
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            if st.mse_store.get(target).is_none() {
                st.mse_store.attach(
                    target,
                    MseSourceData {
                        current_src: src,
                        ..MseSourceData::default()
                    },
                );
            }
            Value::Bool(true)
        }
        694 => {
            let target = args.first().and_then(|v| node_from(*v, &vm.heap));
            let Some(target) = target else {
                return Value::Bool(false);
            };
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            st.mse_store.detach(target);
            st.media_store.clear_mse_metadata(target);
            Value::Bool(true)
        }
        695 => {
            let target = args.first().and_then(|v| node_from(*v, &vm.heap));
            let Some(target) = target else {
                return Value::Bool(false);
            };
            let start = args.get(1).map_or(0.0, |v| v.to_f64(&vm.heap));
            let end = args.get(2).map_or(0.0, |v| v.to_f64(&vm.heap));
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .mse_store
                .remove_range(target, start, end);
            Value::Bool(true)
        }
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
            funcs.push(handler);
        }
        if funcs.is_empty() {
            continue;
        }
        let ev = vm.heap.alloc_object(None);
        set_str(&mut vm.heap, ev, "type", ty);
        for func in funcs {
            vm.queue_callback(func, wrapper, vec![Value::Obj(ev)]);
            queued += 1;
        }
    }
    queued
}
