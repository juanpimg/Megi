//! Fast container span inspection for ISO BMFF (fMP4) and WebM segments.

use boa_engine::object::ObjectInitializer;
use boa_engine::property::Attribute;
use boa_engine::{Context, JsNativeError, JsResult, JsValue, js_string};

use crate::runtime::buffer_source::extract_buffer_source_bytes;

struct SegmentInspection {
    init_duration: Option<f64>,
    timescale: Option<u32>,
    seg_start: Option<f64>,
    seg_end: Option<f64>,
    has_boxes: bool,
    has_init: bool,
    has_media: bool,
    encrypted: bool,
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
            b"ftyp" => {
                info.has_init = true;
            }
            b"moov" => {
                info.has_init = true;
                walk_isobmff(payload, info.timescale.unwrap_or(fallback_timescale), info);
            }
            b"moof" => {
                info.has_media = true;
                walk_isobmff(payload, info.timescale.unwrap_or(fallback_timescale), info);
            }
            b"mdat" => {
                info.has_media = true;
            }
            b"trak" | b"mdia" | b"minf" | b"stbl" | b"traf" => {
                walk_isobmff(payload, info.timescale.unwrap_or(fallback_timescale), info);
            }
            b"pssh" | b"encv" | b"enca" | b"sinf" => {
                info.encrypted = true;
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

pub(crate) fn mse_inspect_segment(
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
        has_init: false,
        has_media: false,
        encrypted: false,
    };
    walk_isobmff(&bytes, fallback_ts, &mut info);

    let is_webm = bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]);
    let webm_has_tracks = is_webm && bytes.windows(4).any(|w| w == [0x16, 0x54, 0xAE, 0x6B]);
    let webm_has_cluster = is_webm && bytes.windows(4).any(|w| w == [0x1F, 0x43, 0xB6, 0x75]);
    let init_only = (info.has_init && !info.has_media) || (webm_has_tracks && !webm_has_cluster);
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
        .property(js_string!("initOnly"), init_only, Attribute::all())
        .property(js_string!("initDuration"), init_dur, Attribute::all())
        .property(js_string!("timescale"), ts, Attribute::all())
        .property(js_string!("segmentStart"), start, Attribute::all())
        .property(js_string!("segmentEnd"), end, Attribute::all())
        .property(js_string!("encrypted"), info.encrypted, Attribute::all())
        .property(
            js_string!("byteLength"),
            bytes.len() as f64,
            Attribute::all(),
        )
        .build();
    Ok(JsValue::from(out))
}
