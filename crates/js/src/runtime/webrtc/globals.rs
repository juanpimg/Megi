//! Boa JS constructors and signaling callbacks for `RTCPeerConnection` (M10#3).

use boa_engine::object::FunctionObjectBuilder;
use boa_engine::object::builtins::JsArray;
use boa_engine::property::Attribute;

use super::media::{
    build_data_channel, ctor_ice_candidate, ctor_media_stream, ctor_media_track, ctor_session_desc,
    enqueue_microtask, id_prop, make_track_obj, rtc_promise_reject, rtc_promise_resolve,
};
use crate::runtime::*;

fn pc_add_track(this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(pc_id) = id_prop(this, "__rtc_pc", context) else {
        return Ok(JsValue::undefined());
    };
    let Some(track_obj) = args.first().and_then(JsValue::as_object) else {
        return Err(JsNativeError::typ()
            .with_message("addTrack requires a MediaStreamTrack")
            .into());
    };
    let kind = track_obj
        .get(js_string!("kind"), context)?
        .to_string(context)?
        .to_std_string_escaped();
    let tid = track_obj
        .get(js_string!("id"), context)?
        .to_string(context)?
        .to_std_string_escaped();
    if let Ok(mut host) = host_cell(context) {
        host.webrtc.add_track(pc_id, kind, tid);
    }
    let mut sender = ObjectInitializer::new(context);
    sender.property(
        js_string!("track"),
        JsValue::from(track_obj),
        Attribute::all(),
    );
    Ok(JsValue::from(sender.build()))
}

fn pc_create_data_channel(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let pc_id = id_prop(this, "__rtc_pc", context)
        .ok_or_else(|| JsNativeError::typ().with_message("invalid RTCPeerConnection"))?;
    let label = args
        .first()
        .and_then(JsValue::as_string)
        .map(|s| s.to_std_string_escaped())
        .unwrap_or_else(|| "data".to_owned());
    let dc_id = {
        let mut host = host_cell(context)?;
        host.webrtc
            .create_channel(pc_id, label.clone())
            .map_err(|e| JsNativeError::range().with_message(e))?
    };
    Ok(JsValue::from(build_data_channel(
        dc_id, &label, "open", context,
    )))
}

fn pc_create_sdp(this: &JsValue, kind: &'static str, context: &mut Context) -> JsResult<JsValue> {
    let Some(pc_id) = id_prop(this, "__rtc_pc", context) else {
        return rtc_promise_reject("invalid RTCPeerConnection", context);
    };
    let sdp = {
        let host = host_ref(context)?;
        match host.webrtc.build_sdp(pc_id) {
            Ok(s) => s,
            Err(e) => {
                drop(host);
                return rtc_promise_reject(e, context);
            }
        }
    };
    let mut obj = ObjectInitializer::new(context);
    obj.property(js_string!("type"), js_string!(kind), Attribute::all());
    obj.property(js_string!("sdp"), js_string!(sdp), Attribute::all());
    rtc_promise_resolve(JsValue::from(obj.build()), context)
}

fn pc_set_local_desc(this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(pc_id) = id_prop(this, "__rtc_pc", context) else {
        return rtc_promise_reject("invalid RTCPeerConnection", context);
    };
    let desc = args
        .first()
        .and_then(JsValue::as_object)
        .ok_or_else(|| JsNativeError::typ().with_message("expected RTCSessionDescription"))?;
    let sdp_type = desc
        .get(js_string!("type"), context)?
        .to_string(context)?
        .to_std_string_escaped();
    let (sig, cand_str) = {
        let mut host = host_cell(context)?;
        host.webrtc.set_local_desc(pc_id, &sdp_type)
    };
    if let Some(pc_obj) = this.as_object() {
        let _ = pc_obj.set(
            js_string!("localDescription"),
            JsValue::from(desc),
            false,
            context,
        );
        let _ = pc_obj.set(
            js_string!("signalingState"),
            js_string!(sig),
            false,
            context,
        );
        let fire_ice = FunctionObjectBuilder::new(
            context.realm(),
            NativeFunction::from_copy_closure_with_captures(
                |_this, _args, (pc, cand), ctx| {
                    if let Ok(cb) = pc.get(js_string!("onicecandidate"), ctx)
                        && let Some(callable) = cb.as_callable()
                    {
                        let mut c_obj = ObjectInitializer::new(ctx);
                        c_obj.property(
                            js_string!("candidate"),
                            js_string!(cand.as_str()),
                            Attribute::all(),
                        );
                        c_obj.property(js_string!("sdpMid"), js_string!("0"), Attribute::all());
                        c_obj.property(
                            js_string!("sdpMLineIndex"),
                            JsValue::from(0),
                            Attribute::all(),
                        );
                        let c_built = c_obj.build();
                        let mut ev = ObjectInitializer::new(ctx);
                        ev.property(
                            js_string!("candidate"),
                            JsValue::from(c_built),
                            Attribute::all(),
                        );
                        let ev_val = JsValue::from(ev.build());
                        let _ = callable.call(
                            &JsValue::from(pc.clone()),
                            std::slice::from_ref(&ev_val),
                            ctx,
                        );
                    }
                    Ok(JsValue::undefined())
                },
                (pc_obj, cand_str),
            ),
        )
        .length(0)
        .build();
        enqueue_microtask(fire_ice, context);
    }
    rtc_promise_resolve(JsValue::undefined(), context)
}

fn pc_set_remote_desc(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(pc_id) = id_prop(this, "__rtc_pc", context) else {
        return rtc_promise_reject("invalid RTCPeerConnection", context);
    };
    let desc = args
        .first()
        .and_then(JsValue::as_object)
        .ok_or_else(|| JsNativeError::typ().with_message("expected RTCSessionDescription"))?;
    let sdp_type = desc
        .get(js_string!("type"), context)?
        .to_string(context)?
        .to_std_string_escaped();
    let sdp = desc
        .get(js_string!("sdp"), context)?
        .to_string(context)?
        .to_std_string_escaped();

    let outcome = {
        let mut host = host_cell(context)?;
        match host.webrtc.set_remote_desc(pc_id, &sdp_type, &sdp) {
            Ok(o) => o,
            Err(e) => {
                drop(host);
                return rtc_promise_reject(e, context);
            }
        }
    };
    if let Some(pc_obj) = this.as_object() {
        let _ = pc_obj.set(
            js_string!("remoteDescription"),
            JsValue::from(desc),
            false,
            context,
        );
        let _ = pc_obj.set(
            js_string!("signalingState"),
            js_string!(outcome.signaling_state),
            false,
            context,
        );
        let _ = pc_obj.set(
            js_string!("connectionState"),
            js_string!(outcome.connection_state),
            false,
            context,
        );
        if !outcome.incoming_tracks.is_empty() {
            let track_vals: Vec<JsValue> = outcome
                .incoming_tracks
                .iter()
                .map(|spec| JsValue::from(make_track_obj(&spec.kind, &spec.id, context)))
                .collect();
            let tracks_arr = JsArray::from_iter(track_vals, context);
            let fire_tracks = FunctionObjectBuilder::new(
                context.realm(),
                NativeFunction::from_copy_closure_with_captures(
                    |_this, _args, (pc, tracks), ctx| {
                        if let Ok(cb) = pc.get(js_string!("ontrack"), ctx)
                            && let Some(callable) = cb.as_callable()
                        {
                            let len = tracks.length(ctx)?;
                            for i in 0..len {
                                let t_val = tracks.get(i, ctx)?;
                                let mut ev = ObjectInitializer::new(ctx);
                                ev.property(js_string!("track"), t_val, Attribute::all());
                                let ev_val = JsValue::from(ev.build());
                                let _ = callable.call(
                                    &JsValue::from(pc.clone()),
                                    std::slice::from_ref(&ev_val),
                                    ctx,
                                );
                            }
                        }
                        Ok(JsValue::undefined())
                    },
                    (pc_obj.clone(), tracks_arr),
                ),
            )
            .length(0)
            .build();
            enqueue_microtask(fire_tracks, context);
        }
    }

    for (recv_pc, dc_id, label) in outcome.new_channels {
        let dc_obj = build_data_channel(dc_id, &label, "open", context);
        let recv_obj = host_ref(context)
            .ok()
            .and_then(|h| h.webrtc.peer_obj(recv_pc));
        if let Some(pc_val) = recv_obj.and_then(|v| v.as_object()) {
            let fire_dc = FunctionObjectBuilder::new(
                context.realm(),
                NativeFunction::from_copy_closure_with_captures(
                    |_this, _args, (pc, dc), ctx| {
                        if let Ok(cb) = pc.get(js_string!("ondatachannel"), ctx)
                            && let Some(callable) = cb.as_callable()
                        {
                            let mut ev = ObjectInitializer::new(ctx);
                            ev.property(
                                js_string!("channel"),
                                JsValue::from(dc.clone()),
                                Attribute::all(),
                            );
                            let ev_val = JsValue::from(ev.build());
                            let _ = callable.call(
                                &JsValue::from(pc.clone()),
                                std::slice::from_ref(&ev_val),
                                ctx,
                            );
                        }
                        Ok(JsValue::undefined())
                    },
                    (pc_val, dc_obj),
                ),
            )
            .length(0)
            .build();
            enqueue_microtask(fire_dc, context);
        }
    }

    rtc_promise_resolve(JsValue::undefined(), context)
}

fn pc_add_ice_candidate(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let state = id_prop(this, "__rtc_pc", context).and_then(|pc_id| {
        host_cell(context)
            .ok()
            .and_then(|mut host| host.webrtc.mark_ice_connected(pc_id))
    });
    if let Some(state) = state
        && let Some(pc_obj) = this.as_object()
    {
        let _ = pc_obj.set(
            js_string!("iceConnectionState"),
            js_string!(state),
            false,
            context,
        );
    }
    rtc_promise_resolve(JsValue::undefined(), context)
}

fn ctor_peer_connection(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let mut pc = ObjectInitializer::new(context);
    pc.property(
        js_string!("signalingState"),
        js_string!("stable"),
        Attribute::all(),
    );
    pc.property(
        js_string!("iceConnectionState"),
        js_string!("new"),
        Attribute::all(),
    );
    pc.property(
        js_string!("connectionState"),
        js_string!("new"),
        Attribute::all(),
    );
    pc.property(
        js_string!("localDescription"),
        JsValue::null(),
        Attribute::all(),
    );
    pc.property(
        js_string!("remoteDescription"),
        JsValue::null(),
        Attribute::all(),
    );
    pc.property(
        js_string!("onicecandidate"),
        JsValue::null(),
        Attribute::all(),
    );
    pc.property(
        js_string!("ondatachannel"),
        JsValue::null(),
        Attribute::all(),
    );
    pc.property(js_string!("ontrack"), JsValue::null(), Attribute::all());
    pc.function(
        native(|this, _args, ctx| pc_create_sdp(this, "offer", ctx)),
        js_string!("createOffer"),
        0,
    );
    pc.function(
        native(|this, _args, ctx| pc_create_sdp(this, "answer", ctx)),
        js_string!("createAnswer"),
        0,
    );
    pc.function(
        native(pc_set_local_desc),
        js_string!("setLocalDescription"),
        1,
    );
    pc.function(
        native(pc_set_remote_desc),
        js_string!("setRemoteDescription"),
        1,
    );
    pc.function(
        native(pc_add_ice_candidate),
        js_string!("addIceCandidate"),
        1,
    );
    pc.function(
        native(pc_create_data_channel),
        js_string!("createDataChannel"),
        1,
    );
    pc.function(native(pc_add_track), js_string!("addTrack"), 2);
    let obj = pc.build();
    let pc_id = {
        let mut host = host_cell(context)?;
        host.webrtc
            .create_peer(JsValue::from(obj.clone()))
            .map_err(|e| JsNativeError::range().with_message(e))?
    };
    let _ = obj.set(
        js_string!("__rtc_pc"),
        JsValue::from(pc_id as f64),
        false,
        context,
    );
    Ok(JsValue::from(obj))
}

/// Installs global `RTCPeerConnection`, `RTCSessionDescription`, `RTCIceCandidate`,
/// `MediaStream`, and `MediaStreamTrack` constructors (M10#3).
pub(crate) fn install_webrtc_globals(context: &mut Context) -> Result<(), JsError> {
    type RtcCtor = fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue>;
    let entries: [(&str, RtcCtor); 5] = [
        ("RTCPeerConnection", ctor_peer_connection),
        ("RTCSessionDescription", ctor_session_desc),
        ("RTCIceCandidate", ctor_ice_candidate),
        ("MediaStreamTrack", ctor_media_track),
        ("MediaStream", ctor_media_stream),
    ];
    for (name, func) in entries {
        let ctor = FunctionObjectBuilder::new(context.realm(), native(func))
            .name(js_string!(name))
            .length(1)
            .constructor(true)
            .build();
        context
            .global_object()
            .set(js_string!(name), JsValue::from(ctor), false, context)
            .map_err(|e| JsError::Internal(e.to_string()))?;
    }
    Ok(())
}
