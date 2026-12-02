//! Boa bindings for `HTMLMediaElement` decoupled via `MediaOps` (never imports `Host`).

use boa_engine::object::ObjectInitializer;
use boa_engine::property::Attribute;
use boa_engine::{Context, JsNativeError, JsResult, JsValue, NativeFunction, Source, js_string};

use crate::host::host_ref;

use super::ops::{MediaAction, MediaOps, can_play_type_mime_with};

const MEDIA_PRELUDE: &str = include_str!("media_prelude.js");

fn require_ops(context: &Context) -> JsResult<MediaOps> {
    MediaOps::from_context(context).ok_or_else(|| {
        JsNativeError::error()
            .with_message("media ops unavailable")
            .into()
    })
}

fn require_handle(this: &JsValue, context: &mut Context) -> JsResult<u32> {
    let obj = this.as_object().ok_or_else(|| {
        JsNativeError::typ().with_message("media method called on non-object receiver")
    })?;
    let val = obj.get(js_string!("__megi_node"), context)?;
    val.as_number()
        .filter(|n| *n >= 0.0 && *n <= u32::MAX as f64 && n.fract() == 0.0)
        .map(|n| n as u32)
        .ok_or_else(|| {
            JsNativeError::typ()
                .with_message("invalid DOM media node handle")
                .into()
        })
}

fn can_play_type(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let mime = match args.first() {
        Some(v) if !v.is_undefined() => v.to_string(context)?.to_std_string_escaped(),
        _ => String::new(),
    };
    let has_provider = host_ref(context)
        .ok()
        .and_then(|h| h.media_decode_provider())
        .is_some();
    let external = super::external_media_codecs() || has_provider;
    Ok(JsValue::from(js_string!(can_play_type_mime_with(
        &mime, external
    ))))
}

fn media_snapshot(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let ops = require_ops(context)?;
    let handle = require_handle(this, context)?;
    let s = (ops.snapshot)(context, handle);
    let obj = ObjectInitializer::new(context)
        .property(
            js_string!("currentSrc"),
            JsValue::from(js_string!(s.current_src)),
            Attribute::all(),
        )
        .property(
            js_string!("currentTime"),
            JsValue::from(s.current_time),
            Attribute::all(),
        )
        .property(
            js_string!("duration"),
            JsValue::from(s.duration),
            Attribute::all(),
        )
        .property(
            js_string!("paused"),
            JsValue::from(s.paused),
            Attribute::all(),
        )
        .property(
            js_string!("ended"),
            JsValue::from(s.ended),
            Attribute::all(),
        )
        .property(
            js_string!("seeking"),
            JsValue::from(s.seeking),
            Attribute::all(),
        )
        .property(
            js_string!("volume"),
            JsValue::from(s.volume),
            Attribute::all(),
        )
        .property(
            js_string!("muted"),
            JsValue::from(s.muted),
            Attribute::all(),
        )
        .property(
            js_string!("playbackRate"),
            JsValue::from(s.playback_rate),
            Attribute::all(),
        )
        .property(
            js_string!("loop"),
            JsValue::from(s.loop_enabled),
            Attribute::all(),
        )
        .property(
            js_string!("readyState"),
            JsValue::from(s.ready_state),
            Attribute::all(),
        )
        .property(
            js_string!("networkState"),
            JsValue::from(s.network_state),
            Attribute::all(),
        )
        .property(
            js_string!("videoWidth"),
            JsValue::from(s.video_width),
            Attribute::all(),
        )
        .property(
            js_string!("videoHeight"),
            JsValue::from(s.video_height),
            Attribute::all(),
        )
        .property(
            js_string!("errorCode"),
            JsValue::from(s.error_code),
            Attribute::all(),
        )
        .build();
    Ok(JsValue::from(obj))
}

fn run_action(this: &JsValue, context: &mut Context, action: MediaAction) -> JsResult<bool> {
    let ops = require_ops(context)?;
    let handle = require_handle(this, context)?;
    (ops.mutate)(context, handle, action).map_err(|msg| {
        if matches!(action, MediaAction::SetVolume(_)) {
            JsNativeError::range().with_message(msg).into()
        } else {
            JsNativeError::typ().with_message(msg).into()
        }
    })
}

fn media_play(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    Ok(JsValue::from(run_action(this, context, MediaAction::Play)?))
}

fn media_pause(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    Ok(JsValue::from(run_action(
        this,
        context,
        MediaAction::Pause,
    )?))
}

fn media_seek(this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let secs = args
        .first()
        .ok_or_else(|| JsNativeError::typ().with_message("missing currentTime argument"))?
        .to_number(context)?;
    let _ = run_action(this, context, MediaAction::Seek(secs))?;
    Ok(JsValue::undefined())
}

fn media_seek_complete(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let _ = run_action(this, context, MediaAction::SeekComplete)?;
    Ok(JsValue::undefined())
}

fn media_set_num(this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let key = args
        .first()
        .map(|v| v.to_string(context))
        .transpose()?
        .map(|s| s.to_std_string_escaped())
        .unwrap_or_default();
    let val = args
        .get(1)
        .map(|v| v.to_number(context))
        .transpose()?
        .unwrap_or(0.0);
    let action = match key.as_str() {
        "volume" => MediaAction::SetVolume(val),
        "playbackRate" => MediaAction::SetPlaybackRate(val),
        _ => return Ok(JsValue::undefined()),
    };
    let _ = run_action(this, context, action)?;
    Ok(JsValue::undefined())
}

fn media_set_bool(this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let key = args
        .first()
        .map(|v| v.to_string(context))
        .transpose()?
        .map(|s| s.to_std_string_escaped())
        .unwrap_or_default();
    let val = args.get(1).is_some_and(JsValue::to_boolean);
    let action = match key.as_str() {
        "muted" => MediaAction::SetMuted(val),
        "loop" => MediaAction::SetLoop(val),
        _ => return Ok(JsValue::undefined()),
    };
    let _ = run_action(this, context, action)?;
    Ok(JsValue::undefined())
}

fn media_reset(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let _ = run_action(this, context, MediaAction::ResetSource)?;
    Ok(JsValue::undefined())
}

fn media_first_source(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let ops = require_ops(context)?;
    let handle = require_handle(this, context)?;
    let src = (ops.first_source)(context, handle);
    Ok(JsValue::from(js_string!(src)))
}

fn install_hook(
    context: &mut Context,
    name: &str,
    func: fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue>,
) -> Result<(), String> {
    context
        .register_global_builtin_callable(js_string!(name), 0, NativeFunction::from_fn_ptr(func))
        .map_err(|err| err.to_string())
}

/// Installs native media hooks and evaluates the JS prelude defining `HTMLMediaElement` et al.
pub(crate) fn install_js(context: &mut Context) -> Result<(), String> {
    install_hook(context, "__megi_media_can_play_type", can_play_type)?;
    install_hook(context, "__megi_media_snapshot", media_snapshot)?;
    install_hook(context, "__megi_media_play", media_play)?;
    install_hook(context, "__megi_media_pause", media_pause)?;
    install_hook(context, "__megi_media_seek", media_seek)?;
    install_hook(context, "__megi_media_seeked", media_seek_complete)?;
    install_hook(context, "__megi_media_set_num", media_set_num)?;
    install_hook(context, "__megi_media_set_bool", media_set_bool)?;
    install_hook(context, "__megi_media_reset", media_reset)?;
    install_hook(context, "__megi_media_first_source", media_first_source)?;
    context
        .eval(Source::from_bytes(MEDIA_PRELUDE))
        .map(|_| ())
        .map_err(|err| err.to_string())?;
    super::mse::install_js(context)
}
