//! WebRTC JS helper builders, DataChannel, MediaStream/Track, and SDP/ICE descriptors (M10#3).

use boa_engine::object::FunctionObjectBuilder;
use boa_engine::object::builtins::{JsArray, JsFunction, JsPromise};
use boa_engine::property::Attribute;

use crate::runtime::*;

pub(crate) fn rtc_promise_resolve(value: JsValue, context: &mut Context) -> JsResult<JsValue> {
    JsPromise::new(
        move |resolvers, context| {
            resolvers
                .resolve
                .call(&JsValue::undefined(), std::slice::from_ref(&value), context)?;
            Ok(JsValue::undefined())
        },
        context,
    )
    .map(JsValue::from)
}

pub(crate) fn rtc_promise_reject(msg: &str, context: &mut Context) -> JsResult<JsValue> {
    let reason = JsValue::from(js_string!(msg));
    JsPromise::new(
        move |resolvers, context| {
            resolvers.reject.call(
                &JsValue::undefined(),
                std::slice::from_ref(&reason),
                context,
            )?;
            Ok(JsValue::undefined())
        },
        context,
    )
    .map(JsValue::from)
}

pub(crate) fn enqueue_microtask(task: JsFunction, context: &mut Context) {
    if let Ok(p) = JsPromise::new(
        |resolvers, ctx| {
            resolvers.resolve.call(&JsValue::undefined(), &[], ctx)?;
            Ok(JsValue::undefined())
        },
        context,
    ) {
        let _ = p.then(Some(task), None, context);
    }
}

pub(crate) fn id_prop(val: &JsValue, key: &str, context: &mut Context) -> Option<usize> {
    val.as_object()
        .and_then(|o| o.get(js_string!(key), context).ok())
        .and_then(|v| v.as_number())
        .filter(|n| *n >= 0.0)
        .map(|n| n as usize)
}

pub(crate) fn make_track_obj(kind: &str, id: &str, context: &mut Context) -> JsObject {
    let mut track = ObjectInitializer::new(context);
    track.property(js_string!("kind"), js_string!(kind), Attribute::all());
    track.property(js_string!("id"), js_string!(id), Attribute::all());
    track.property(
        js_string!("readyState"),
        js_string!("live"),
        Attribute::all(),
    );
    track.property(js_string!("enabled"), JsValue::from(true), Attribute::all());
    track.function(
        NativeFunction::from_copy_closure(|this, _, ctx| {
            if let Some(o) = this.as_object() {
                let _ = o.set(js_string!("readyState"), js_string!("ended"), false, ctx);
            }
            Ok(JsValue::undefined())
        }),
        js_string!("stop"),
        0,
    );
    track.build()
}

pub(crate) fn build_data_channel(
    dc_id: usize,
    label: &str,
    state: &str,
    context: &mut Context,
) -> JsObject {
    let mut dc = ObjectInitializer::new(context);
    dc.property(
        js_string!("__rtc_dc"),
        JsValue::from(dc_id as f64),
        Attribute::empty(),
    );
    dc.property(js_string!("label"), js_string!(label), Attribute::all());
    dc.property(
        js_string!("readyState"),
        js_string!(state),
        Attribute::all(),
    );
    dc.property(js_string!("onmessage"), JsValue::null(), Attribute::all());
    dc.property(js_string!("onopen"), JsValue::null(), Attribute::all());
    dc.function(native(dc_send), js_string!("send"), 1);
    dc.function(
        NativeFunction::from_copy_closure(|this, _, ctx| {
            if let Some(o) = this.as_object() {
                let _ = o.set(js_string!("readyState"), js_string!("closed"), false, ctx);
            }
            Ok(JsValue::undefined())
        }),
        js_string!("close"),
        0,
    );
    let obj = dc.build();
    if let Ok(mut host) = host_cell(context) {
        host.webrtc
            .attach_channel_obj(dc_id, JsValue::from(obj.clone()));
    }
    obj
}

fn dc_send(this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(dc_id) = id_prop(this, "__rtc_dc", context) else {
        return Ok(JsValue::undefined());
    };
    let payload = args
        .first()
        .cloned()
        .unwrap_or_else(|| JsValue::from(js_string!("")));
    let delivery = FunctionObjectBuilder::new(
        context.realm(),
        NativeFunction::from_copy_closure_with_captures(
            |_this, _args, (dc_id, msg), ctx| {
                let target_obj = host_ref(ctx).ok().and_then(|h| {
                    h.webrtc
                        .paired_channel_id(*dc_id)
                        .and_then(|rid| h.webrtc.channel_obj(rid))
                });
                if let Some(obj) = target_obj.and_then(|v| v.as_object())
                    && let Ok(cb) = obj.get(js_string!("onmessage"), ctx)
                    && let Some(callable) = cb.as_callable()
                {
                    let mut ev = ObjectInitializer::new(ctx);
                    ev.property(js_string!("data"), msg.clone(), Attribute::all());
                    let ev_val = JsValue::from(ev.build());
                    let _ = callable.call(&JsValue::from(obj), std::slice::from_ref(&ev_val), ctx);
                }
                Ok(JsValue::undefined())
            },
            (dc_id, payload),
        ),
    )
    .length(0)
    .build();
    enqueue_microtask(delivery, context);
    Ok(JsValue::undefined())
}

pub(crate) fn ctor_session_desc(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let init = args
        .first()
        .and_then(JsValue::as_object)
        .ok_or_else(|| JsNativeError::typ().with_message("expected RTCSessionDescriptionInit"))?;
    let ty = init.get(js_string!("type"), context)?;
    let sdp = init.get(js_string!("sdp"), context)?;
    let mut obj = ObjectInitializer::new(context);
    obj.property(js_string!("type"), ty, Attribute::all());
    obj.property(js_string!("sdp"), sdp, Attribute::all());
    Ok(JsValue::from(obj.build()))
}

pub(crate) fn ctor_ice_candidate(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let init = args
        .first()
        .and_then(JsValue::as_object)
        .ok_or_else(|| JsNativeError::typ().with_message("expected RTCIceCandidateInit"))?;
    let cand = init.get(js_string!("candidate"), context)?;
    let mid = init.get(js_string!("sdpMid"), context)?;
    let mut obj = ObjectInitializer::new(context);
    obj.property(js_string!("candidate"), cand, Attribute::all());
    obj.property(js_string!("sdpMid"), mid, Attribute::all());
    Ok(JsValue::from(obj.build()))
}

pub(crate) fn ctor_media_track(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let kind = args
        .first()
        .and_then(JsValue::as_string)
        .map(|s| s.to_std_string_escaped())
        .unwrap_or_else(|| "video".to_owned());
    let id = args
        .get(1)
        .and_then(JsValue::as_string)
        .map(|s| s.to_std_string_escaped())
        .unwrap_or_else(|| "track-0".to_owned());
    Ok(JsValue::from(make_track_obj(&kind, &id, context)))
}

pub(crate) fn ctor_media_stream(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let tracks = if let Some(arr) = args.first().and_then(JsValue::as_object) {
        let len = arr.get(js_string!("length"), context)?.to_u32(context)?;
        let mut vec = Vec::with_capacity(len as usize);
        for i in 0..len {
            vec.push(arr.get(i, context)?);
        }
        JsArray::from_iter(vec, context)
    } else {
        JsArray::from_iter([], context)
    };
    let mut stream = ObjectInitializer::new(context);
    stream.property(
        js_string!("__tracks"),
        JsValue::from(tracks),
        Attribute::empty(),
    );
    stream.function(
        native(|this, _, ctx| {
            let Some(o) = this.as_object() else {
                return Ok(JsValue::from(JsArray::from_iter([], ctx)));
            };
            o.get(js_string!("__tracks"), ctx)
        }),
        js_string!("getTracks"),
        0,
    );
    Ok(JsValue::from(stream.build()))
}
