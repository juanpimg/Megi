//! Boa JS bindings for `navigator.xr`, `XRSession`, `XRReferenceSpace`, `XRFrame`, `XRViewerPose` (M10#2).

use std::sync::Arc;

use boa_engine::object::FunctionObjectBuilder;
use boa_engine::object::builtins::{JsArray, JsPromise};
use boa_engine::property::Attribute;

use crate::host::{XrDeviceAdapter, XrFrameData, XrPose, XrSessionMode};
use crate::runtime::*;

fn xr_promise_resolve(value: JsValue, context: &mut Context) -> JsResult<JsValue> {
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

fn xr_promise_reject_not_supported(reason_msg: &str, context: &mut Context) -> JsResult<JsValue> {
    let mut err = ObjectInitializer::new(context);
    err.property(
        js_string!("name"),
        js_string!("NotSupportedError"),
        Attribute::all(),
    );
    err.property(
        js_string!("message"),
        js_string!(reason_msg),
        Attribute::all(),
    );
    let reason = JsValue::from(err.build());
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

fn adapter_supports(
    adapter: Option<&Arc<dyn XrDeviceAdapter>>,
    mode_name: &str,
) -> Option<XrSessionMode> {
    let mode = XrSessionMode::from_js_name(mode_name)?;
    let dev = adapter?;
    dev.supports_mode(mode).then_some(mode)
}

fn session_id_of(this: &JsValue, context: &mut Context) -> Option<usize> {
    this.as_object()
        .and_then(|o| o.get(js_string!("__xr_sid"), context).ok())
        .and_then(|v| v.as_number())
        .filter(|n| *n >= 0.0)
        .map(|n| n as usize)
}

fn build_dom_point(x: f32, y: f32, z: f32, w: f32, context: &mut Context) -> JsObject {
    let mut pt = ObjectInitializer::new(context);
    pt.property(
        js_string!("x"),
        JsValue::from(f64::from(x)),
        Attribute::all(),
    );
    pt.property(
        js_string!("y"),
        JsValue::from(f64::from(y)),
        Attribute::all(),
    );
    pt.property(
        js_string!("z"),
        JsValue::from(f64::from(z)),
        Attribute::all(),
    );
    pt.property(
        js_string!("w"),
        JsValue::from(f64::from(w)),
        Attribute::all(),
    );
    pt.build()
}

fn build_rigid_transform(pose: XrPose, context: &mut Context) -> JsObject {
    let pos = build_dom_point(
        pose.position[0],
        pose.position[1],
        pose.position[2],
        1.0,
        context,
    );
    let ori = build_dom_point(
        pose.orientation[0],
        pose.orientation[1],
        pose.orientation[2],
        pose.orientation[3],
        context,
    );
    let mut tf = ObjectInitializer::new(context);
    tf.property(js_string!("position"), JsValue::from(pos), Attribute::all());
    tf.property(
        js_string!("orientation"),
        JsValue::from(ori),
        Attribute::all(),
    );
    tf.build()
}

fn build_viewer_pose(data: &XrFrameData, context: &mut Context) -> JsValue {
    let tf = build_rigid_transform(data.viewer_pose, context);
    let mut views_vec = Vec::with_capacity(data.views.len());
    for v in &data.views {
        let proj = JsArray::from_iter(
            v.projection_matrix
                .iter()
                .map(|m| JsValue::from(f64::from(*m))),
            context,
        );
        let v_tf = build_rigid_transform(v.pose, context);
        let mut view = ObjectInitializer::new(context);
        view.property(js_string!("eye"), js_string!(v.eye), Attribute::all());
        view.property(
            js_string!("transform"),
            JsValue::from(v_tf),
            Attribute::all(),
        );
        view.property(
            js_string!("projectionMatrix"),
            JsValue::from(proj),
            Attribute::all(),
        );
        views_vec.push(JsValue::from(view.build()));
    }
    let views = JsArray::from_iter(views_vec, context);
    let mut pose = ObjectInitializer::new(context);
    pose.property(js_string!("transform"), JsValue::from(tf), Attribute::all());
    pose.property(js_string!("views"), JsValue::from(views), Attribute::all());
    JsValue::from(pose.build())
}

fn build_xr_frame(session_obj: JsObject, data: XrFrameData, context: &mut Context) -> JsValue {
    let viewer_pose = build_viewer_pose(&data, context);
    let get_viewer_pose = FunctionObjectBuilder::new(
        context.realm(),
        NativeFunction::from_copy_closure_with_captures(
            |_this, args, pose_val, context| {
                let Some(ref_obj) = args.first().and_then(JsValue::as_object) else {
                    return Ok(JsValue::null());
                };
                if ref_obj.get(js_string!("__xr_ref"), context)?.as_boolean() != Some(true) {
                    return Ok(JsValue::null());
                }
                Ok(pose_val.clone())
            },
            viewer_pose,
        ),
    )
    .length(1)
    .build();

    let mut frame = ObjectInitializer::new(context);
    frame.property(
        js_string!("session"),
        JsValue::from(session_obj),
        Attribute::all(),
    );
    frame.function(
        NativeFunction::from_copy_closure(|_, _, _| Ok(JsValue::null())),
        js_string!("getPose"),
        2,
    );
    frame.property(
        js_string!("getViewerPose"),
        JsValue::from(get_viewer_pose),
        Attribute::all(),
    );
    JsValue::from(frame.build())
}

fn session_request_ref_space(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(sid) = session_id_of(this, context) else {
        return xr_promise_reject_not_supported("invalid XRSession", context);
    };
    let ended = host_ref(context).is_ok_and(|h| h.webxr.is_ended(sid));
    if ended {
        return xr_promise_reject_not_supported("XRSession already ended", context);
    }
    let kind = args
        .first()
        .and_then(JsValue::as_string)
        .map(|s| s.to_std_string_escaped())
        .unwrap_or_else(|| "local".to_owned());
    if !matches!(
        kind.as_str(),
        "viewer" | "local" | "local-floor" | "bounded-floor" | "unbounded"
    ) {
        return xr_promise_reject_not_supported("unsupported XRReferenceSpaceType", context);
    }
    let mut ref_space = ObjectInitializer::new(context);
    ref_space.property(
        js_string!("__xr_ref"),
        JsValue::from(true),
        Attribute::empty(),
    );
    ref_space.property(js_string!("type"), js_string!(kind), Attribute::all());
    xr_promise_resolve(JsValue::from(ref_space.build()), context)
}

fn session_add_event_listener(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(sid) = session_id_of(this, context) else {
        return Ok(JsValue::undefined());
    };
    let kind = args
        .first()
        .and_then(JsValue::as_string)
        .map(|s| s.to_std_string_escaped())
        .unwrap_or_default();
    if kind == "end"
        && let Some(cb) = args.get(1)
        && let Ok(mut host) = host_cell(context)
    {
        host.webxr.add_end_listener(sid, cb.clone());
    }
    Ok(JsValue::undefined())
}

fn session_end(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(sid) = session_id_of(this, context) else {
        return xr_promise_resolve(JsValue::undefined(), context);
    };
    let listeners = {
        let Ok(mut host) = host_cell(context) else {
            return xr_promise_resolve(JsValue::undefined(), context);
        };
        host.webxr.end_session(sid)
    };
    let mut ev = ObjectInitializer::new(context);
    ev.property(js_string!("type"), js_string!("end"), Attribute::all());
    ev.property(js_string!("session"), this.clone(), Attribute::all());
    let ev_val = JsValue::from(ev.build());
    for cb in listeners {
        if let Some(callable) = cb.as_callable() {
            let _ = callable.call(this, std::slice::from_ref(&ev_val), context);
        }
    }
    xr_promise_resolve(JsValue::undefined(), context)
}

fn session_request_animation_frame(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(sid) = session_id_of(this, context) else {
        return Ok(JsValue::from(0));
    };
    let Some(cb) = args.first().filter(|v| v.is_callable()).cloned() else {
        return Ok(JsValue::from(0));
    };
    let session_obj = this
        .as_object()
        .ok_or_else(|| JsNativeError::typ().with_message("invalid XRSession"))?;
    let next_step = {
        let mut host = host_cell(context)?;
        let Some((mode, frame_idx)) = host.webxr.advance_frame(sid) else {
            return Ok(JsValue::from(0));
        };
        let frame_data = host
            .xr_adapter
            .as_ref()
            .and_then(|dev| dev.next_frame(mode, frame_idx));
        (frame_idx, frame_data)
    };
    let (frame_idx, Some(data)) = next_step else {
        return Ok(JsValue::from(0));
    };
    let time = data.time_ms;
    let frame_val = build_xr_frame(session_obj, data, context);
    let tick_fn = FunctionObjectBuilder::new(
        context.realm(),
        NativeFunction::from_copy_closure_with_captures(
            |_this, _args, (cb_val, t, f_val, sid), context| {
                let ended = host_ref(context).is_ok_and(|h| h.webxr.is_ended(*sid));
                if !ended && let Some(callable) = cb_val.as_callable() {
                    let _ = callable.call(
                        &JsValue::undefined(),
                        &[JsValue::from(*t), f_val.clone()],
                        context,
                    );
                }
                Ok(JsValue::undefined())
            },
            (cb, time, frame_val, sid),
        ),
    )
    .length(0)
    .build();
    let trigger = JsPromise::new(
        |resolvers, ctx| {
            resolvers.resolve.call(&JsValue::undefined(), &[], ctx)?;
            Ok(JsValue::undefined())
        },
        context,
    )?;
    let _ = trigger.then(Some(tick_fn), None, context);
    Ok(JsValue::from((frame_idx + 1) as f64))
}

fn xr_is_session_supported(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let mode_name = args
        .first()
        .and_then(JsValue::as_string)
        .map(|s| s.to_std_string_escaped())
        .unwrap_or_default();
    let supported = host_ref(context)
        .ok()
        .and_then(|h| adapter_supports(h.xr_adapter.as_ref(), &mode_name))
        .is_some();
    xr_promise_resolve(JsValue::from(supported), context)
}

fn xr_request_session(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let mode_name = args
        .first()
        .and_then(JsValue::as_string)
        .map(|s| s.to_std_string_escaped())
        .unwrap_or_default();
    let sid = {
        let mut host = host_cell(context)?;
        let Some(mode) = adapter_supports(host.xr_adapter.as_ref(), &mode_name) else {
            drop(host);
            return xr_promise_reject_not_supported(
                "WebXR session mode unsupported by host adapter",
                context,
            );
        };
        match host.webxr.start_session(mode) {
            Ok(id) => id,
            Err(msg) => {
                drop(host);
                return xr_promise_reject_not_supported(msg, context);
            }
        }
    };
    let mut session = ObjectInitializer::new(context);
    session.property(
        js_string!("__xr_sid"),
        JsValue::from(sid as f64),
        Attribute::empty(),
    );
    session.property(js_string!("mode"), js_string!(mode_name), Attribute::all());
    session.property(
        js_string!("visibilityState"),
        js_string!("visible"),
        Attribute::all(),
    );
    session.function(
        native(session_request_ref_space),
        js_string!("requestReferenceSpace"),
        1,
    );
    session.function(
        native(session_request_animation_frame),
        js_string!("requestAnimationFrame"),
        1,
    );
    session.function(
        native(session_add_event_listener),
        js_string!("addEventListener"),
        2,
    );
    session.function(native(session_end), js_string!("end"), 0);
    xr_promise_resolve(JsValue::from(session.build()), context)
}

/// Builds `navigator.xr` (`XRSystem`, W3C WebXR Device API §3).
pub(crate) fn build_navigator_xr(context: &mut Context) -> JsObject {
    let mut xr = ObjectInitializer::new(context);
    xr.function(
        native(xr_is_session_supported),
        js_string!("isSessionSupported"),
        1,
    );
    xr.function(native(xr_request_session), js_string!("requestSession"), 1);
    xr.build()
}
