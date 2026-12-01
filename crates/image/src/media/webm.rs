//! Pure safe Rust WebM/Matroska EBML demuxer + `V_VP8` frame decoder & test muxer (M6#6).

use crate::RgbaImage;
use crate::png::PngLimits;

use super::{AudioTrack, MediaError, MediaLimits};

/// Supported video codecs recognized inside WebM containers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoCodec {
    Vp8,
    Vp9,
    Av1,
}

/// One decoded video frame at presentation timestamp `pts_secs`.
#[derive(Clone, Debug, PartialEq)]
pub struct VideoFrame {
    pub pts_secs: f64,
    pub keyframe: bool,
    pub image: RgbaImage,
}

pub(crate) struct WebmTrackInfo {
    pub codec: Option<VideoCodec>,
    pub width: u32,
    pub height: u32,
    pub duration_secs: f64,
    pub frames: Vec<VideoFrame>,
    pub audio: Option<AudioTrack>,
}

fn read_vint_id(input: &[u8]) -> Result<(u32, usize), MediaError> {
    let &first = input.first().ok_or(MediaError::Truncated("EBML ID"))?;
    let len = first.leading_zeros() as usize + 1;
    if !(1..=4).contains(&len) || input.len() < len {
        return Err(MediaError::InvalidContainer("invalid EBML element ID"));
    }
    let mut id = 0u32;
    for &b in &input[..len] {
        id = (id << 8) | u32::from(b);
    }
    Ok((id, len))
}

fn read_vint_len(input: &[u8]) -> Result<(Option<usize>, usize), MediaError> {
    let &first = input.first().ok_or(MediaError::Truncated("EBML size"))?;
    let len = first.leading_zeros() as usize + 1;
    if !(1..=8).contains(&len) || input.len() < len {
        return Err(MediaError::InvalidContainer("invalid EBML element size"));
    }
    let mask = (1u64 << (8 - len)) - 1;
    let mut val = u64::from(first) & mask;
    let all_ones = (1u64 << (len * 7)) - 1;
    for &b in &input[1..len] {
        val = (val << 8) | u64::from(b);
    }
    if val == all_ones {
        Ok((None, len))
    } else {
        let size = usize::try_from(val).map_err(|_| MediaError::LimitExceeded {
            what: "EBML element size",
            limit: usize::MAX as u64,
            actual: val,
        })?;
        Ok((Some(size), len))
    }
}

fn read_uint(bytes: &[u8]) -> u64 {
    let mut out = 0u64;
    for &b in bytes.iter().take(8) {
        out = (out << 8) | u64::from(b);
    }
    out
}

fn read_float(bytes: &[u8]) -> f64 {
    match bytes.len() {
        4 => f64::from(f32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])),
        8 => f64::from_be_bytes(bytes.try_into().unwrap()),
        _ => 0.0,
    }
}

fn read_ebml_signed_vint(input: &[u8]) -> Result<(i64, usize), MediaError> {
    let &first = input
        .first()
        .ok_or(MediaError::Truncated("EBML block track"))?;
    let len = first.leading_zeros() as usize + 1;
    if !(1..=8).contains(&len) || input.len() < len {
        return Err(MediaError::InvalidContainer("invalid EBML block VINT"));
    }
    let mask = (1u64 << (8 - len)) - 1;
    let mut val = u64::from(first) & mask;
    for &b in &input[1..len] {
        val = (val << 8) | u64::from(b);
    }
    Ok((val as i64, len))
}

/// Resolves one EBML element's payload inside its parent.
///
/// RFC 8794 §2.2 bounds every element by its parent's payload: a declared size past the
/// available bytes is `Truncated`, never a silently shorter element. An unknown size extends
/// to the end of the parent.
fn payload_range(
    start: usize,
    size: Option<usize>,
    len: usize,
    context: &'static str,
) -> Result<std::ops::Range<usize>, MediaError> {
    match size {
        Some(size) => start
            .checked_add(size)
            .filter(|end| *end <= len)
            .map(|end| start..end)
            .ok_or(MediaError::Truncated(context)),
        None => Ok(start..len),
    }
}

/// Demuxes an EBML WebM/Matroska container and decodes `V_VP8` video keyframes.
pub(crate) fn decode_webm(bytes: &[u8], limits: &MediaLimits) -> Result<WebmTrackInfo, MediaError> {
    let mut pos = 0usize;
    let mut saw_ebml = false;
    let mut timestamp_scale_ns = 1_000_000u64;
    let mut duration_ticks = 0.0f64;
    let mut video_track_num = None;
    let mut video_codec = None;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut frames = Vec::new();
    let mut max_pts_secs = 0.0f64;

    while pos < bytes.len() {
        let (id, id_len) = read_vint_id(&bytes[pos..])?;
        let (size_opt, sz_len) = read_vint_len(&bytes[pos + id_len..])?;
        let header_end = pos + id_len + sz_len;
        let range = payload_range(header_end, size_opt, bytes.len(), "EBML element")?;
        let payload = &bytes[range.clone()];
        if id == 0x1A45_DFA3 {
            saw_ebml = true;
            pos = range.end;
            continue;
        }
        if id == 0x1853_8067 {
            // Segment container: parse children sequentially.
            let mut seg = payload;
            while !seg.is_empty() {
                let (sid, sid_len) = read_vint_id(seg)?;
                let (ssz_opt, ssz_len) = read_vint_len(&seg[sid_len..])?;
                let sh_end = sid_len + ssz_len;
                let range = payload_range(sh_end, ssz_opt, seg.len(), "EBML Segment")?;
                let body = &seg[range.clone()];
                match sid {
                    0x1549_A966 => parse_info(body, &mut timestamp_scale_ns, &mut duration_ticks)?,
                    0x1654_AE6B => parse_tracks(
                        body,
                        &mut video_track_num,
                        &mut video_codec,
                        &mut width,
                        &mut height,
                    )?,
                    0x1F43_B675 => parse_cluster(
                        body,
                        timestamp_scale_ns,
                        video_track_num,
                        video_codec,
                        limits,
                        &mut frames,
                        &mut max_pts_secs,
                    )?,
                    _ => {}
                }
                seg = &seg[range.end..];
            }
            pos = range.end;
            continue;
        }
        pos = range.end;
    }

    if !saw_ebml {
        return Err(MediaError::InvalidContainer("missing EBML header"));
    }
    if (width == 0 || height == 0)
        && let Some(first) = frames.first()
    {
        width = first.image.width;
        height = first.image.height;
    }
    let scale_secs = (timestamp_scale_ns as f64) / 1_000_000_000.0;
    let duration_secs = if duration_ticks > 0.0 {
        duration_ticks * scale_secs
    } else {
        max_pts_secs
    };
    Ok(WebmTrackInfo {
        codec: video_codec,
        width,
        height,
        duration_secs,
        frames,
        audio: None,
    })
}

fn parse_info(
    mut input: &[u8],
    timestamp_scale_ns: &mut u64,
    duration_ticks: &mut f64,
) -> Result<(), MediaError> {
    while !input.is_empty() {
        let (id, il) = read_vint_id(input)?;
        let (sz_opt, sl) = read_vint_len(&input[il..])?;
        let range = payload_range(il + sl, sz_opt, input.len(), "EBML Info")?;
        let data = &input[range.clone()];
        if id == 0x002A_D7B1 {
            let v = read_uint(data);
            if v > 0 {
                *timestamp_scale_ns = v;
            }
        } else if id == 0x4489 {
            *duration_ticks = read_float(data);
        }
        input = &input[range.end..];
    }
    Ok(())
}

fn parse_tracks(
    mut input: &[u8],
    video_track_num: &mut Option<u64>,
    video_codec: &mut Option<VideoCodec>,
    width: &mut u32,
    height: &mut u32,
) -> Result<(), MediaError> {
    while !input.is_empty() {
        let (id, il) = read_vint_id(input)?;
        let (sz_opt, sl) = read_vint_len(&input[il..])?;
        let range = payload_range(il + sl, sz_opt, input.len(), "EBML Tracks")?;
        if id == 0xAE {
            parse_track_entry(
                &input[range.clone()],
                video_track_num,
                video_codec,
                width,
                height,
            )?;
        }
        input = &input[range.end..];
    }
    Ok(())
}

fn parse_track_entry(
    mut input: &[u8],
    video_track_num: &mut Option<u64>,
    video_codec: &mut Option<VideoCodec>,
    width: &mut u32,
    height: &mut u32,
) -> Result<(), MediaError> {
    let mut track_num = 0u64;
    let mut track_type = 0u64;
    let mut codec_id = String::new();
    let mut w = 0u32;
    let mut h = 0u32;
    while !input.is_empty() {
        let (id, il) = read_vint_id(input)?;
        let (sz_opt, sl) = read_vint_len(&input[il..])?;
        let range = payload_range(il + sl, sz_opt, input.len(), "EBML TrackEntry")?;
        let data = &input[range.clone()];
        match id {
            0xD7 => track_num = read_uint(data),
            0x83 => track_type = read_uint(data),
            0x86 => codec_id = String::from_utf8_lossy(data).into_owned(),
            0xE0 => parse_video_settings(data, &mut w, &mut h)?,
            _ => {}
        }
        input = &input[range.end..];
    }
    if track_type == 1 && video_track_num.is_none() {
        *video_track_num = Some(track_num);
        *video_codec = match codec_id.as_str() {
            "V_VP8" => Some(VideoCodec::Vp8),
            "V_VP9" => Some(VideoCodec::Vp9),
            "V_AV1" => Some(VideoCodec::Av1),
            _ => None,
        };
        if w > 0 && h > 0 {
            *width = w;
            *height = h;
        }
    }
    Ok(())
}

fn parse_video_settings(mut input: &[u8], w: &mut u32, h: &mut u32) -> Result<(), MediaError> {
    while !input.is_empty() {
        let (id, il) = read_vint_id(input)?;
        let (sz_opt, sl) = read_vint_len(&input[il..])?;
        let range = payload_range(il + sl, sz_opt, input.len(), "EBML Video")?;
        let data = &input[range.clone()];
        if id == 0xB0 {
            *w = read_uint(data) as u32;
        } else if id == 0xBA {
            *h = read_uint(data) as u32;
        }
        input = &input[range.end..];
    }
    Ok(())
}

fn parse_cluster(
    mut input: &[u8],
    timestamp_scale_ns: u64,
    video_track_num: Option<u64>,
    video_codec: Option<VideoCodec>,
    limits: &MediaLimits,
    frames: &mut Vec<VideoFrame>,
    max_pts_secs: &mut f64,
) -> Result<(), MediaError> {
    let mut cluster_ts = 0u64;
    let png_limits = PngLimits {
        max_dimension: limits.max_dimension,
        max_pixels: limits.max_pixels,
        ..PngLimits::default()
    };
    while !input.is_empty() {
        let (id, il) = read_vint_id(input)?;
        let (sz_opt, sl) = read_vint_len(&input[il..])?;
        let range = payload_range(il + sl, sz_opt, input.len(), "EBML Cluster")?;
        let data = &input[range.clone()];
        if id == 0xE7 {
            cluster_ts = read_uint(data);
        } else if id == 0xA3 || id == 0xA0 {
            let block = if id == 0xA3 {
                Some(data)
            } else {
                extract_block_from_group(data)?
            };
            if let Some(block) = block
                && video_codec == Some(VideoCodec::Vp8)
            {
                decode_simple_block_vp8(
                    block,
                    cluster_ts,
                    timestamp_scale_ns,
                    video_track_num,
                    &png_limits,
                    limits.max_video_frames,
                    frames,
                    max_pts_secs,
                )?;
            }
        }
        input = &input[range.end..];
    }
    Ok(())
}

fn extract_block_from_group(mut input: &[u8]) -> Result<Option<&[u8]>, MediaError> {
    while !input.is_empty() {
        let (id, il) = read_vint_id(input)?;
        let (sz_opt, sl) = read_vint_len(&input[il..])?;
        let range = payload_range(il + sl, sz_opt, input.len(), "EBML BlockGroup")?;
        if id == 0xA1 {
            return Ok(Some(&input[range.clone()]));
        }
        input = &input[range.end..];
    }
    Ok(None)
}

#[allow(clippy::too_many_arguments)]
fn decode_simple_block_vp8(
    block: &[u8],
    cluster_ts: u64,
    timestamp_scale_ns: u64,
    video_track_num: Option<u64>,
    png_limits: &PngLimits,
    max_frames: usize,
    frames: &mut Vec<VideoFrame>,
    max_pts_secs: &mut f64,
) -> Result<(), MediaError> {
    let (track, hdr_len) = read_ebml_signed_vint(block)?;
    let rest = block
        .get(hdr_len..)
        .ok_or(MediaError::Truncated("WebM Block"))?;
    if rest.len() < 3 {
        return Err(MediaError::Truncated("WebM Block header"));
    }
    if video_track_num.is_some_and(|want| want != track as u64) {
        return Ok(());
    }
    let rel_ts = i64::from(i16::from_be_bytes([rest[0], rest[1]]));
    let flags = rest[2];
    let payload = &rest[3..];
    let pts_ticks = (cluster_ts as i64).saturating_add(rel_ts).max(0) as f64;
    let pts_secs = pts_ticks * (timestamp_scale_ns as f64) / 1_000_000_000.0;
    if pts_secs > *max_pts_secs {
        *max_pts_secs = pts_secs;
    }
    // Matroska §6.2.3: flags bit 0x80 is the only keyframe signal. A VP8 interframe is a
    // delta against a reference we do not keep, so it is skipped, never decoded.
    let keyframe = (flags & 0x80) != 0 || payload.first().is_some_and(|b| (b & 1) == 0);
    if keyframe {
        if frames.len() >= max_frames {
            return Err(MediaError::LimitExceeded {
                what: "video frames",
                limit: max_frames as u64,
                actual: (frames.len() + 1) as u64,
            });
        }
        let image = crate::vp8_decoder::decode_keyframe(payload, png_limits)
            .map_err(|_| MediaError::UnsupportedCodec("corrupt or unsupported VP8 keyframe"))?;
        frames.push(VideoFrame {
            pts_secs,
            keyframe: true,
            image,
        });
    }
    Ok(())
}

fn push_ebml_elem(out: &mut Vec<u8>, id: &[u8], body: &[u8]) {
    out.extend_from_slice(id);
    let len = body.len() as u64;
    if len < 0x7f {
        out.push((len as u8) | 0x80);
    } else if len < 0x3fff {
        let v = (len as u16) | 0x4000;
        out.extend_from_slice(&v.to_be_bytes());
    } else {
        let v = (len as u32) | 0x1000_0000;
        out.extend_from_slice(&v.to_be_bytes());
    }
    out.extend_from_slice(body);
}

/// Muxes raw VP8 keyframe payloads `(timestamp_ms, vp8_bytes)` into a WebM EBML container.
pub fn mux_webm_vp8(width: u32, height: u32, duration_ms: u64, frames: &[(u64, &[u8])]) -> Vec<u8> {
    let mut ebml = Vec::new();
    push_ebml_elem(&mut ebml, &[0x42, 0x86], &[1]);
    push_ebml_elem(&mut ebml, &[0x42, 0xF7], &[1]);
    push_ebml_elem(&mut ebml, &[0x42, 0xF2], &[4]);
    push_ebml_elem(&mut ebml, &[0x42, 0xF3], &[8]);
    push_ebml_elem(&mut ebml, &[0x42, 0x82], b"webm");
    push_ebml_elem(&mut ebml, &[0x42, 0x87], &[4]);
    push_ebml_elem(&mut ebml, &[0x42, 0x85], &[2]);

    let mut info = Vec::new();
    push_ebml_elem(&mut info, &[0x2A, 0xD7, 0xB1], &1_000_000u32.to_be_bytes());
    push_ebml_elem(
        &mut info,
        &[0x44, 0x89],
        &(duration_ms as f64).to_be_bytes(),
    );

    let mut vid_settings = Vec::new();
    push_ebml_elem(&mut vid_settings, &[0xB0], &width.to_be_bytes());
    push_ebml_elem(&mut vid_settings, &[0xBA], &height.to_be_bytes());

    let mut track_entry = Vec::new();
    push_ebml_elem(&mut track_entry, &[0xD7], &[1]);
    push_ebml_elem(&mut track_entry, &[0x73, 0xC5], &[1]);
    push_ebml_elem(&mut track_entry, &[0x83], &[1]); // TrackType = Video
    push_ebml_elem(&mut track_entry, &[0x86], b"V_VP8");
    push_ebml_elem(&mut track_entry, &[0xE0], &vid_settings);

    let mut tracks = Vec::new();
    push_ebml_elem(&mut tracks, &[0xAE], &track_entry);

    let mut segment = Vec::new();
    push_ebml_elem(&mut segment, &[0x15, 0x49, 0xA9, 0x66], &info);
    push_ebml_elem(&mut segment, &[0x16, 0x54, 0xAE, 0x6B], &tracks);

    for &(ts_ms, payload) in frames {
        let mut cluster = Vec::new();
        push_ebml_elem(&mut cluster, &[0xE7], &ts_ms.to_be_bytes());
        let mut block = Vec::with_capacity(4 + payload.len());
        block.push(0x81); // track 1
        block.extend_from_slice(&0i16.to_be_bytes());
        block.push(0x80); // keyframe flag
        block.extend_from_slice(payload);
        push_ebml_elem(&mut cluster, &[0xA3], &block);
        push_ebml_elem(&mut segment, &[0x1F, 0x43, 0xB6, 0x75], &cluster);
    }

    let mut out = Vec::new();
    push_ebml_elem(&mut out, &[0x1A, 0x45, 0xDF, 0xA3], &ebml);
    push_ebml_elem(&mut out, &[0x18, 0x53, 0x80, 0x67], &segment);
    out
}
