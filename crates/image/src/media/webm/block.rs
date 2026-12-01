//! Matroska block header, lacing and VP8 keyframe extraction (RFC 9559 §10).
//!
//! A `SimpleBlock` (or the `Block` inside a `BlockGroup`) starts with a VINT track number, a
//! signed 16-bit timestamp relative to the cluster and one flags octet; the flags carry the
//! two-bit lacing mode (§10.1). With lacing the block then holds `frame_count_minus_one`, the
//! sizes of every frame but the last, and the frames themselves (§10.3): decoding the whole
//! block as one frame feeds lace metadata to the codec.

use std::ops::Range;

use crate::png::PngLimits;

use super::VideoFrame;
use super::ebml::{read_signed_vint, read_vint};
use crate::media::MediaError;

/// Flags octet bits of a `SimpleBlock`/`Block` (RFC 9559 §10.1, §10.2).
const KEYFRAME_FLAG: u8 = 0x80;
const LACING_MASK: u8 = 0x06;
const LACING_XIPH: u8 = 0x01;
const LACING_FIXED: u8 = 0x02;
const LACING_EBML: u8 = 0x03;

/// One parsed block: its track, relative timestamp, flags and the byte ranges of its frames.
pub(super) struct BlockHeader {
    pub(super) track: u64,
    pub(super) rel_ts: i16,
    pub(super) flags: u8,
    pub(super) frames: Vec<Range<usize>>,
}

impl BlockHeader {
    fn is_keyframe(&self) -> bool {
        self.flags & KEYFRAME_FLAG != 0
    }
}

/// Parses a block payload; frame ranges index into the same slice.
pub(super) fn parse_block(block: &[u8]) -> Result<BlockHeader, MediaError> {
    let (track, track_len) = read_vint(block, "WebM Block track")?;
    let rest = block
        .get(track_len..)
        .ok_or(MediaError::Truncated("WebM Block"))?;
    if rest.len() < 3 {
        return Err(MediaError::Truncated("WebM Block header"));
    }
    let rel_ts = i16::from_be_bytes([rest[0], rest[1]]);
    let flags = rest[2];
    let body_start = track_len + 3;
    let frames = lace_ranges((flags & LACING_MASK) >> 1, &rest[3..], body_start)?;
    Ok(BlockHeader {
        track,
        rel_ts,
        flags,
        frames,
    })
}

/// Splits the bytes after the block header into frame ranges (RFC 9559 §10.3).
fn lace_ranges(
    lacing: u8,
    body: &[u8],
    body_start: usize,
) -> Result<Vec<Range<usize>>, MediaError> {
    let (count, sizes, data) = if lacing == 0 {
        // §10.3.1: no lace head at all — the rest of the block is the single frame.
        (1, Vec::new(), body)
    } else {
        let Some((&count_minus_one, head)) = body.split_first() else {
            return Err(MediaError::Truncated("WebM lace frame count"));
        };
        let count = usize::from(count_minus_one) + 1;
        if count == 1 {
            // §10.3: lacing MUST NOT be used to store a single frame; with no other frame
            // there are no sizes to read and the remaining bytes are the frame.
            (1, Vec::new(), head)
        } else {
            let (sizes, data) = match lacing {
                LACING_XIPH => xiph_lace_sizes(head, count)?,
                LACING_EBML => ebml_lace_sizes(head, count)?,
                LACING_FIXED => fixed_lace_sizes(head, count)?,
                _ => return Err(MediaError::InvalidContainer("unknown WebM lacing mode")),
            };
            (count, sizes, data)
        }
    };
    // §10.3: the lace head stores every size but the last one, which is implied by the block.
    if sizes.len() + 1 != count {
        return Err(MediaError::InvalidContainer("WebM lace size count"));
    }
    let mut frames = Vec::with_capacity(count);
    let mut cursor = body_start + (body.len() - data.len());
    let mut remaining = data.len();
    for size in &sizes {
        if *size > remaining {
            return Err(MediaError::Truncated("WebM lace frame size"));
        }
        frames.push(cursor..cursor + *size);
        cursor += *size;
        remaining -= *size;
    }
    // §10.3.2/§10.3.3: the last frame takes whatever is left in the block.
    frames.push(cursor..cursor + remaining);
    Ok(frames)
}

/// Xiph sizes (RFC 3533 §6): sums of 0xFF octets terminated by an octet below 0xFF.
fn xiph_lace_sizes(data: &[u8], count: usize) -> Result<(Vec<usize>, &[u8]), MediaError> {
    let mut sizes = Vec::with_capacity(count.saturating_sub(1));
    let mut rest = data;
    for _ in 1..count {
        let (size, used) = xiph_size(rest)?;
        sizes.push(size);
        rest = &rest[used..];
    }
    Ok((sizes, rest))
}

fn xiph_size(data: &[u8]) -> Result<(usize, usize), MediaError> {
    let mut size = 0usize;
    for (index, &byte) in data.iter().enumerate() {
        size = size
            .checked_add(usize::from(byte))
            .ok_or(MediaError::InvalidContainer("WebM Xiph lace size"))?;
        if byte != 0xFF {
            return Ok((size, index + 1));
        }
    }
    Err(MediaError::Truncated("WebM Xiph lace size"))
}

/// EBML sizes (RFC 9559 §10.3.3): first size is an unsigned VINT, the rest are signed deltas.
fn ebml_lace_sizes(data: &[u8], count: usize) -> Result<(Vec<usize>, &[u8]), MediaError> {
    let mut sizes = Vec::with_capacity(count);
    let (first, first_len) = read_vint(data, "WebM EBML lace size")?;
    sizes.push(lace_size(first)?);
    let mut rest = &data[first_len..];
    for _ in 1..count.saturating_sub(1) {
        let (delta, used) = read_signed_vint(rest, "WebM EBML lace size delta")?;
        rest = &rest[used..];
        let previous = sizes
            .last()
            .copied()
            .ok_or(MediaError::InvalidContainer("WebM EBML lace size"))?;
        let size = i64::try_from(previous)
            .ok()
            .and_then(|previous| previous.checked_add(delta))
            .and_then(|size| u64::try_from(size).ok())
            .ok_or(MediaError::InvalidContainer("WebM EBML lace size delta"))?;
        sizes.push(lace_size(size)?);
    }
    Ok((sizes, rest))
}

fn lace_size(value: u64) -> Result<usize, MediaError> {
    usize::try_from(value).map_err(|_| MediaError::InvalidContainer("WebM lace frame size"))
}

/// Fixed-size lacing (RFC 9559 §10.3.4): no sizes stored, every frame is the same size.
fn fixed_lace_sizes(data: &[u8], count: usize) -> Result<(Vec<usize>, &[u8]), MediaError> {
    if count == 0 || !data.len().is_multiple_of(count) {
        return Err(MediaError::InvalidContainer(
            "WebM fixed-size lace does not divide the block",
        ));
    }
    Ok((vec![data.len() / count; count - 1], data))
}

/// Decodes the VP8 keyframes of one block (all frames of a lace share its timestamp).
///
/// RFC 9559 §10.3.5: only the first laced frame carries a defined presentation timestamp; the
/// others are contiguous with it, so the block timestamp is applied to every decoded frame.
#[allow(clippy::too_many_arguments)]
pub(super) fn decode_block_vp8(
    block: &[u8],
    cluster_ts: u64,
    timestamp_scale_ns: u64,
    video_track_num: Option<u64>,
    png_limits: &PngLimits,
    max_frames: usize,
    frames: &mut Vec<VideoFrame>,
    max_pts_secs: &mut f64,
) -> Result<(), MediaError> {
    let header = parse_block(block)?;
    if video_track_num.is_some_and(|want| want != header.track) {
        return Ok(());
    }
    let pts_ticks = (cluster_ts as i64)
        .saturating_add(i64::from(header.rel_ts))
        .max(0) as f64;
    let pts_secs = pts_ticks * (timestamp_scale_ns as f64) / 1_000_000_000.0;
    if pts_secs > *max_pts_secs {
        *max_pts_secs = pts_secs;
    }
    // A VP8 interframe is a delta against a reference we do not keep, so it is skipped, never
    // decoded; the keyframe bit applies to the whole block (every frame of the lace).
    if !header.is_keyframe() {
        return Ok(());
    }
    for range in header.frames {
        if frames.len() >= max_frames {
            return Err(MediaError::LimitExceeded {
                what: "video frames",
                limit: max_frames as u64,
                actual: (frames.len() + 1) as u64,
            });
        }
        let payload = block
            .get(range.clone())
            .ok_or(MediaError::Truncated("WebM lace frame"))?;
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

#[cfg(test)]
mod tests {
    use super::{lace_ranges, parse_block};

    #[test]
    fn xiph_size_is_split_into_full_octets() {
        // RFC 3533 §6: 500 -> FF F5, 765 -> FF FF FF 00.
        let mut body = vec![0x01u8, 0xFF, 0xF5];
        body.extend_from_slice(&[0xAB; 503]);
        let ranges = lace_ranges(0x01, &body, 4).expect("xiph lace");
        assert_eq!(ranges, vec![7..507, 507..510]);
    }

    #[test]
    fn fixed_size_lace_that_does_not_divide_is_rejected() {
        let head = [0x02u8, 1, 2, 3, 4];
        assert!(lace_ranges(0x02, &head, 0).is_err());
    }

    #[test]
    fn block_header_reads_the_track_and_flags() {
        let block = [0x81u8, 0x00, 0x64, 0x80, 0xAA];
        let header = parse_block(&block).expect("block");
        assert_eq!(header.track, 1);
        assert_eq!(header.rel_ts, 100);
        assert!(header.is_keyframe());
        assert_eq!(header.frames, vec![4..5]);
    }
}
