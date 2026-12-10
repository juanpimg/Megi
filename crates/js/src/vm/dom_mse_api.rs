//! MSE native hooks (`__megi_mse_*`, ids 690..=695) for the native VM:
//! segment inspection, decode-via-provider, attach/detach, range removal.

use std::sync::{Arc, Mutex, PoisonError};

use super::Vm;
use super::dom_host_state::{NativeHostState, node_from};
use super::dom_interfaces::throw_named;
use super::dom_media::is_mse_type_supported;
use super::dom_media_api::{external_codecs, set_prop, set_str};
use super::dom_mse_store::{DecodedView, MediaFrame, MseSourceData};
use super::heap::Heap;
use super::value::Value;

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

/// Handles native ids `690..=695` (`__megi_mse_*` hooks).
pub(super) fn handle_mse_api(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    vm: &mut Vm,
) -> Value {
    let arg_str = |i: usize| args.get(i).map_or_else(String::new, |v| v.format(&vm.heap));
    let _ = this_val;
    match id {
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
