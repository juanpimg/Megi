//! Native hooks behind the Web Audio / MediaSession JS prelude.
//!
//! The graph/parameter behaviour lives in `audio_prelude.js`; native code supplies the
//! clock, buffer bookkeeping and real WAV decoding through the narrow [`AudioOps`] slot.
//! Every hook degrades gracefully when the slot is absent so worker realms do not abort.

use boa_engine::object::builtins::{JsArray, JsArrayBuffer, JsFloat32Array, JsUint8Array};
use boa_engine::property::Attribute;
use boa_engine::{
    Context, JsNativeError, JsObject, JsResult, JsValue, NativeFunction, Source, js_string,
};

use super::audio::{AudioOps, DecodedAudio, next_audio_id};

const AUDIO_PRELUDE: &str = include_str!("audio_prelude.js");

fn arg(args: &[JsValue], index: usize) -> JsResult<&JsValue> {
    args.get(index).ok_or_else(|| {
        JsNativeError::typ()
            .with_message("audio hook argument missing")
            .into()
    })
}

fn arg_object(args: &[JsValue], index: usize) -> JsResult<JsObject> {
    arg(args, index)?.as_object().ok_or_else(|| {
        JsNativeError::typ()
            .with_message("audio hook needs an object")
            .into()
    })
}

fn arg_number(args: &[JsValue], index: usize, context: &mut Context) -> JsResult<f64> {
    arg(args, index)?.to_number(context)
}

fn arg_string(args: &[JsValue], index: usize, context: &mut Context) -> JsResult<String> {
    Ok(arg(args, index)?
        .to_string(context)?
        .to_std_string_escaped())
}

fn missing_ops() -> boa_engine::JsError {
    JsNativeError::error()
        .with_message("audio ops unavailable")
        .into()
}

/// `AudioContext.currentTime`: the host-provided audio clock in seconds.
fn audio_current_time(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let seconds = AudioOps::from_context(context)
        .map(|ops| (ops.current_time)(context))
        .unwrap_or(0.0);
    Ok(JsValue::from(seconds))
}

/// Records a native buffer allocation and returns its id so the prelude can key analyser
/// state on it. JS owns the authoritative `Float32Array` channels.
fn audio_alloc_buffer(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let channels = arg_number(args, 0, context)? as u32;
    let length = arg_number(args, 1, context)? as u32;
    let rate = arg_number(args, 2, context)? as u32;
    let id = AudioOps::from_context(context)
        .map(|ops| (ops.alloc_buffer)(context, channels, length, rate))
        .unwrap_or_else(next_audio_id);
    Ok(JsValue::from(id))
}

/// Decodes an `ArrayBuffer`/`Uint8Array` WAVE PCM payload for `decodeAudioData`.
fn audio_decode_wav(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let bytes_value = arg(args, 0)?;
    let bytes = bytes_value
        .as_object()
        .and_then(|obj| JsArrayBuffer::from_object(obj.clone()).ok())
        .and_then(|ab| ab.to_vec())
        .or_else(|| {
            bytes_value
                .as_object()
                .and_then(|obj| JsUint8Array::from_object(obj.clone()).ok())
                .and_then(|array| array.to_vec(context).ok())
        })
        .unwrap_or_default();
    let ops = AudioOps::from_context(context).ok_or_else(missing_ops)?;
    let decoded = (ops.decode_wav)(&bytes).ok_or_else(|| {
        JsNativeError::typ().with_message("EncodingError: unsupported audio data")
    })?;
    let DecodedAudio {
        channels,
        length,
        sample_rate,
        samples,
    } = decoded;
    let data = JsArray::from_iter(samples.into_iter().map(JsValue::from), context);
    let result = boa_engine::object::ObjectInitializer::new(context)
        .property(
            js_string!("channels"),
            JsValue::from(channels),
            Attribute::all(),
        )
        .property(
            js_string!("length"),
            JsValue::from(length),
            Attribute::all(),
        )
        .property(
            js_string!("sampleRate"),
            JsValue::from(sample_rate),
            Attribute::all(),
        )
        .property(js_string!("samples"), JsValue::from(data), Attribute::all())
        .build();
    Ok(JsValue::from(result))
}

/// Fills a JS `Float32Array`/`Uint8Array` from the native analyser block.
fn audio_analyser_data(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node = arg_object(args, 0)?;
    let target = arg_object(args, 1)?;
    let byte_mode = arg(args, 2)?.to_boolean();
    let id = ensure_node_id(&node, context)?;
    let ops = AudioOps::from_context(context).ok_or_else(missing_ops)?;
    let bins = (ops.analyser_data)(id);
    if bins.is_empty() {
        return Ok(JsValue::from(false));
    }
    if byte_mode {
        let Ok(array) = JsUint8Array::from_object(target) else {
            return Ok(JsValue::from(false));
        };
        for (i, sample) in bins.iter().enumerate() {
            let db = if *sample == 0.0 {
                -100.0
            } else {
                (20.0 * sample.abs().log10()) as f64
            };
            let byte = ((db + 100.0) / 70.0 * 255.0).round().clamp(0.0, 255.0) as u8;
            array.set(i, JsValue::from(byte), false, context)?;
        }
    } else {
        let Ok(array) = JsFloat32Array::from_object(target) else {
            return Ok(JsValue::from(false));
        };
        for (i, sample) in bins.iter().enumerate() {
            let db = if *sample == 0.0 {
                f64::NEG_INFINITY
            } else {
                (20.0 * sample.abs().log10()) as f64
            };
            array.set(i, JsValue::from(db), false, context)?;
        }
    }
    Ok(JsValue::from(true))
}

/// Assigns a native id to a graph node the first time it is used by a native hook.
fn ensure_node_id(node: &JsObject, context: &mut Context) -> JsResult<u32> {
    let existing = node.get(js_string!("__megi_node"), context)?.as_number();
    if let Some(id) = existing
        && id >= 1.0
    {
        return Ok(id as u32);
    }
    let id = next_audio_id();
    node.set(js_string!("__megi_node"), JsValue::from(id), false, context)?;
    Ok(id)
}

/// Native test/dispatch hook for MediaSession actions registered by `setActionHandler`.
fn media_session_invoke(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let action = arg_string(args, 0, context)?;
    let key = js_string!(format!("__megi_ms_{action}"));
    let global = context.global_object();
    let handler = global.get(key.clone(), context)?;
    let Some(callable) = handler.as_callable() else {
        return Ok(JsValue::from(false));
    };
    let this = JsValue::from(global);
    callable.call(&this, &[], context)?;
    Ok(JsValue::from(true))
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

pub(crate) fn install_audio_js(context: &mut Context) -> Result<(), String> {
    install_hook(context, "__megi_audio_current_time", audio_current_time)?;
    install_hook(context, "__megi_audio_alloc_buffer", audio_alloc_buffer)?;
    install_hook(context, "__megi_audio_decode_wav", audio_decode_wav)?;
    install_hook(context, "__megi_audio_analyser_data", audio_analyser_data)?;
    install_hook(context, "__megiMediaSessionInvoke", media_session_invoke)?;
    context
        .eval(Source::from_bytes(AUDIO_PRELUDE))
        .map(|_| ())
        .map_err(|e| e.to_string())
}
