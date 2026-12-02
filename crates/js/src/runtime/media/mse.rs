//! Native support helpers for Media Source Extensions (`MediaSource` / `SourceBuffer`).
//!
//! Decoupled from `Host` and sibling `megi-image` (per the workspace DAG); provides MIME
//! validation per W3C Media Source Extensions §3.1 and fast container span inspection for
//! ISO BMFF (fMP4) and WebM segments.

use boa_engine::object::ObjectInitializer;
use boa_engine::object::builtins::JsArray;
use boa_engine::property::Attribute;
use boa_engine::{Context, JsNativeError, JsResult, JsValue, NativeFunction, Source, js_string};

use crate::host::host_ref;
use crate::runtime::buffer_source::extract_buffer_source_bytes;
use crate::runtime::media::DecodedMediaView;

const MSE_PRELUDE: &str = include_str!("mse_prelude.js");

/// W3C MSE §3.1 codec support check for `MediaSource.isTypeSupported`.
pub(crate) fn is_mse_type_supported(mime: &str, external: bool) -> bool {
    let trimmed = mime.trim();
    if trimmed.is_empty() {
        return false;
    }
    let mut parts = trimmed.split(';');
    let essence = parts.next().unwrap_or("").trim().to_ascii_lowercase();
    let mut codecs_val = String::new();
    for param in parts {
        let p = param.trim();
        if let Some((k, v)) = p.split_once('=')
            && k.trim().eq_ignore_ascii_case("codecs")
        {
            codecs_val = v.trim().trim_matches('"').trim_matches('\'').to_owned();
        }
    }
    let tokens: Vec<String> = codecs_val
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    match essence.as_str() {
        "video/mp4" | "audio/mp4" => {
            external
                && !tokens.is_empty()
                && tokens.iter().all(|c| {
                    let prefix = c.split('.').next().unwrap_or("");
                    matches!(
                        prefix,
                        "avc1"
                            | "avc3"
                            | "hvc1"
                            | "hev1"
                            | "vp09"
                            | "av01"
                            | "mp4a"
                            | "opus"
                            | "flac"
                    )
                })
        }
        "video/webm" => {
            if tokens.is_empty() {
                return true;
            }
            let mut video = false;
            for c in &tokens {
                let prefix = c.split('.').next().unwrap_or("");
                match prefix {
                    "vp8" => video = true,
                    "vp9" | "vp09" | "av01" if external => video = true,
                    "opus" | "vorbis" if external => {}
                    _ => return false,
                }
            }
            video
        }
        "audio/webm" => {
            external
                && !tokens.is_empty()
                && tokens
                    .iter()
                    .all(|c| matches!(c.as_str(), "opus" | "vorbis"))
        }
        _ => false,
    }
}

fn mse_is_type_supported(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let mime = match args.first() {
        Some(v) if !v.is_undefined() => v.to_string(context)?.to_std_string_escaped(),
        _ => String::new(),
    };
    let has_provider = host_ref(context)
        .ok()
        .and_then(|h| h.media_decode_provider())
        .is_some();
    let external = super::external_media_codecs() || has_provider;
    Ok(JsValue::from(is_mse_type_supported(&mime, external)))
}

struct SegmentInspection {
    init_duration: Option<f64>,
    timescale: Option<u32>,
    seg_start: Option<f64>,
    seg_end: Option<f64>,
    has_boxes: bool,
}

fn read_be_u32(data: &[u8], off: usize) -> Option<u32> {
    data.get(off..off + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn read_be_u64(data: &[u8], off: usize) -> Option<u64> {
    data.get(off..off + 8)
        .map(|b| u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
}

fn walk_isobmff(mut data: &[u8], fallback_timescale: u32, info: &mut SegmentInspection) {
    while data.len() >= 8 {
        let raw_size = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
        let tag = [data[4], data[5], data[6], data[7]];
        let (hdr, total) = match raw_size {
            0 => (8, data.len()),
            1 => {
                if data.len() < 16 {
                    return;
                }
                let ext = u64::from_be_bytes([
                    data[8], data[9], data[10], data[11], data[12], data[13], data[14], data[15],
                ]) as usize;
                (16, ext)
            }
            n if n >= 8 => (8, n),
            _ => return,
        };
        if total > data.len() || total < hdr {
            return;
        }
        info.has_boxes = true;
        let payload = &data[hdr..total];
        match &tag {
            b"moov" | b"trak" | b"mdia" | b"moof" | b"traf" => {
                walk_isobmff(payload, info.timescale.unwrap_or(fallback_timescale), info);
            }
            b"mvhd" | b"mdhd" => {
                if payload.len() >= 4 {
                    let version = payload[0];
                    let (ts, dur) = if version == 1 && payload.len() >= 28 {
                        (read_be_u32(payload, 16), read_be_u64(payload, 20))
                    } else if version == 0 && payload.len() >= 20 {
                        (
                            read_be_u32(payload, 12),
                            read_be_u32(payload, 16).map(u64::from),
                        )
                    } else {
                        (None, None)
                    };
                    if let Some(scale) = ts.filter(|&s| s > 0) {
                        if &tag == b"mdhd" || info.timescale.is_none() {
                            info.timescale = Some(scale);
                        }
                        if let Some(d) = dur.filter(|&d| d > 0) {
                            let secs = d as f64 / scale as f64;
                            if &tag == b"mdhd" || info.init_duration.is_none() {
                                info.init_duration = Some(secs);
                            }
                        }
                    }
                }
            }
            b"tfdt" => {
                if payload.len() >= 4 {
                    let version = payload[0];
                    let decode_time = if version == 1 && payload.len() >= 12 {
                        read_be_u64(payload, 4)
                    } else if version == 0 && payload.len() >= 8 {
                        read_be_u32(payload, 4).map(u64::from)
                    } else {
                        None
                    };
                    if let Some(dt) = decode_time {
                        let scale = info.timescale.unwrap_or(fallback_timescale).max(1) as f64;
                        info.seg_start = Some(dt as f64 / scale);
                    }
                }
            }
            b"trun" if payload.len() >= 8 => {
                let flags = u32::from_be_bytes([0, payload[1], payload[2], payload[3]]);
                let count = read_be_u32(payload, 4).unwrap_or(0) as usize;
                let mut cur = 8;
                if (flags & 0x0001) != 0 {
                    cur += 4;
                }
                if (flags & 0x0004) != 0 {
                    cur += 4;
                }
                let has_dur = (flags & 0x0100) != 0;
                let has_size = (flags & 0x0200) != 0;
                let has_flags = (flags & 0x0400) != 0;
                let has_cto = (flags & 0x0800) != 0;
                let mut total_ticks = 0u64;
                for _ in 0..count.min(4096) {
                    let need = (has_dur as usize
                        + has_size as usize
                        + has_flags as usize
                        + has_cto as usize)
                        * 4;
                    if cur + need > payload.len() {
                        break;
                    }
                    if has_dur {
                        total_ticks += read_be_u32(payload, cur).unwrap_or(0) as u64;
                        cur += 4;
                    }
                    if has_size {
                        cur += 4;
                    }
                    if has_flags {
                        cur += 4;
                    }
                    if has_cto {
                        cur += 4;
                    }
                }
                let scale = info.timescale.unwrap_or(fallback_timescale).max(1) as f64;
                let start = info.seg_start.unwrap_or(0.0);
                info.seg_start = Some(start);
                info.seg_end = Some(start + total_ticks as f64 / scale);
            }
            _ => {}
        }
        data = &data[total..];
    }
}

fn mse_inspect_segment(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(obj) = args.first().and_then(JsValue::as_object) else {
        return Err(JsNativeError::typ()
            .with_message("appendBuffer requires an ArrayBuffer or TypedArray")
            .into());
    };
    let Some(bytes) = extract_buffer_source_bytes(&obj, context)? else {
        return Err(JsNativeError::typ()
            .with_message("appendBuffer source is not a BufferSource")
            .into());
    };
    let fallback_ts = args
        .get(1)
        .and_then(|v| v.to_number(context).ok())
        .filter(|n| n.is_finite() && *n > 0.0)
        .map(|n| n as u32)
        .unwrap_or(1000);

    let mut info = SegmentInspection {
        init_duration: None,
        timescale: None,
        seg_start: None,
        seg_end: None,
        has_boxes: false,
    };
    walk_isobmff(&bytes, fallback_ts, &mut info);

    let is_webm = bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]);
    let init_dur = info.init_duration.map(JsValue::from).unwrap_or_default();
    let ts = info.timescale.map(JsValue::from).unwrap_or_default();
    let start = info.seg_start.map(JsValue::from).unwrap_or_default();
    let end = info.seg_end.map(JsValue::from).unwrap_or_default();

    let out = ObjectInitializer::new(context)
        .property(
            js_string!("valid"),
            info.has_boxes || is_webm || !bytes.is_empty(),
            Attribute::all(),
        )
        .property(js_string!("initDuration"), init_dur, Attribute::all())
        .property(js_string!("timescale"), ts, Attribute::all())
        .property(js_string!("segmentStart"), start, Attribute::all())
        .property(js_string!("segmentEnd"), end, Attribute::all())
        .property(
            js_string!("byteLength"),
            bytes.len() as f64,
            Attribute::all(),
        )
        .build();
    Ok(JsValue::from(out))
}

fn build_decoded_view_js(view: &DecodedMediaView, context: &mut Context) -> JsResult<JsValue> {
    let frames_array = JsArray::new(context)?;
    for frame in &view.frames {
        let fobj = ObjectInitializer::new(context)
            .property(js_string!("ptsSecs"), frame.pts_secs, Attribute::all())
            .property(js_string!("width"), frame.width, Attribute::all())
            .property(js_string!("height"), frame.height, Attribute::all())
            .property(
                js_string!("byteLength"),
                frame.rgba.len() as f64,
                Attribute::all(),
            )
            .build();
        frames_array.push(JsValue::from(fobj), context)?;
    }
    let out = ObjectInitializer::new(context)
        .property(js_string!("hasProvider"), true, Attribute::all())
        .property(js_string!("ok"), true, Attribute::all())
        .property(
            js_string!("durationSecs"),
            view.duration_secs,
            Attribute::all(),
        )
        .property(js_string!("width"), view.width, Attribute::all())
        .property(js_string!("height"), view.height, Attribute::all())
        .property(js_string!("sampleRate"), view.sample_rate, Attribute::all())
        .property(js_string!("channels"), view.channels, Attribute::all())
        .property(
            js_string!("pcmLength"),
            view.pcm.len() as f64,
            Attribute::all(),
        )
        .property(
            js_string!("frames"),
            JsValue::from(frames_array),
            Attribute::all(),
        )
        .build();
    Ok(JsValue::from(out))
}

fn resolve_element_node(arg: Option<&JsValue>, context: &mut Context) -> Option<megi_core::NodeId> {
    let obj = arg?.as_object()?;
    let handle = obj
        .get(js_string!("__megi_node"), context)
        .ok()?
        .as_number()?;
    if !(0.0..=u32::MAX as f64).contains(&handle) || handle.fract() != 0.0 {
        return None;
    }
    let idx = handle as usize;
    host_ref(context)
        .ok()
        .and_then(|h| h.nodes.get(idx).copied())
}

fn mse_attach_element(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(node) = resolve_element_node(args.first(), context) else {
        return Ok(JsValue::from(false));
    };
    let src = match args.get(1) {
        Some(v) if !v.is_undefined() => v.to_string(context)?.to_std_string_escaped(),
        _ => String::new(),
    };
    let _ = crate::runtime::with_context_host(context, |host| {
        if host.mse_media.metadata(node).is_none() {
            host.mse_media.attach(
                node,
                crate::runtime::media::MseSourceData {
                    current_src: src,
                    ..Default::default()
                },
            );
        }
    });
    Ok(JsValue::from(true))
}

fn mse_detach_element(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(node) = resolve_element_node(args.first(), context) else {
        return Ok(JsValue::from(false));
    };
    let _ = crate::runtime::with_context_host(context, |host| {
        host.mse_media.detach(node);
        host.media.clear_mse_metadata(node);
    });
    Ok(JsValue::from(true))
}

fn mse_decode_segment(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(obj) = args.first().and_then(JsValue::as_object) else {
        return Err(JsNativeError::typ()
            .with_message("__megi_mse_decode requires a BufferSource")
            .into());
    };
    let Some(bytes) = extract_buffer_source_bytes(&obj, context)? else {
        return Err(JsNativeError::typ()
            .with_message("decode source is not a BufferSource")
            .into());
    };
    let mime = match args.get(1) {
        Some(v) if !v.is_undefined() => v.to_string(context)?.to_std_string_escaped(),
        _ => String::new(),
    };
    let element_node = resolve_element_node(args.get(2), context);
    let offset_secs = args
        .get(3)
        .and_then(|v| v.to_number(context).ok())
        .filter(|n| n.is_finite())
        .unwrap_or(0.0);
    let provider = host_ref(context)
        .ok()
        .and_then(|h| h.media_decode_provider());
    let Some(provider) = provider else {
        let out = ObjectInitializer::new(context)
            .property(js_string!("hasProvider"), false, Attribute::all())
            .property(js_string!("ok"), false, Attribute::all())
            .build();
        return Ok(JsValue::from(out));
    };
    match provider(&bytes, &mime) {
        Ok(view) => {
            let js_out = build_decoded_view_js(&view, context)?;
            if let Some(node) = element_node {
                let _ = crate::runtime::with_context_host(context, |host| {
                    let src = host
                        .mse_media
                        .metadata(node)
                        .map(|m| m.current_src)
                        .unwrap_or_default();
                    host.mse_media.attach_decoded(node, &src, view, offset_secs);
                    if let Some(meta) = host.mse_media.metadata(node) {
                        host.media.seed_mse_metadata(node, meta);
                    }
                });
            }
            Ok(js_out)
        }
        Err(error) => {
            let out = ObjectInitializer::new(context)
                .property(js_string!("hasProvider"), true, Attribute::all())
                .property(js_string!("ok"), false, Attribute::all())
                .property(js_string!("error"), js_string!(error), Attribute::all())
                .build();
            Ok(JsValue::from(out))
        }
    }
}

pub(crate) fn install_js(context: &mut Context) -> Result<(), String> {
    context
        .register_global_builtin_callable(
            js_string!("__megi_mse_is_type_supported"),
            1,
            NativeFunction::from_fn_ptr(mse_is_type_supported),
        )
        .map_err(|e| e.to_string())?;
    context
        .register_global_builtin_callable(
            js_string!("__megi_mse_inspect_segment"),
            2,
            NativeFunction::from_fn_ptr(mse_inspect_segment),
        )
        .map_err(|e| e.to_string())?;
    context
        .register_global_builtin_callable(
            js_string!("__megi_mse_decode"),
            4,
            NativeFunction::from_fn_ptr(mse_decode_segment),
        )
        .map_err(|e| e.to_string())?;
    context
        .register_global_builtin_callable(
            js_string!("__megi_mse_attach"),
            2,
            NativeFunction::from_fn_ptr(mse_attach_element),
        )
        .map_err(|e| e.to_string())?;
    context
        .register_global_builtin_callable(
            js_string!("__megi_mse_detach"),
            1,
            NativeFunction::from_fn_ptr(mse_detach_element),
        )
        .map_err(|e| e.to_string())?;
    context
        .eval(Source::from_bytes(MSE_PRELUDE))
        .map(|_| ())
        .map_err(|e| e.to_string())
}
