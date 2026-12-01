//! TDD tests for Matroska block lacing (RFC 9559 §10.3).
//!
//! A `SimpleBlock`/`Block` may pack several frames of one track into a single block: the
//! header ends with a one-octet `frame_count_minus_one`, followed by the sizes of every frame
//! but the last (absent for fixed-size lacing), followed by the frames themselves. Treating
//! the whole block as one frame decodes lace metadata as if it were codec payload.

mod common;

use common::{block_with, push_vint, vp8_keyframe, webm_with_blocks, xiph_size};
use megi_image::media::{MediaError, MediaLimits, decode_media};

fn three_keyframes() -> [Vec<u8>; 3] {
    let payload = vp8_keyframe();
    [payload.clone(), payload.clone(), payload]
}

fn frames_of(frames: &[Vec<u8>; 3]) -> Vec<&[u8]> {
    frames.iter().map(Vec::as_slice).collect()
}

#[test]
fn xiph_laced_block_yields_one_frame_per_lace_entry() {
    let payloads = three_keyframes();
    let mut lacing = vec![0x02u8]; // frame_count_minus_one = 2
    xiph_size(&mut lacing, payloads[0].len());
    xiph_size(&mut lacing, payloads[1].len());
    let block = block_with(1, 0x02, &lacing, &frames_of(&payloads));

    let media = decode_media(&webm_with_blocks(1, &[block]), &MediaLimits::default())
        .expect("xiph laced webm");
    assert_eq!(
        media.video_frames.len(),
        3,
        "RFC 9559 §10.3.2: the lace packs three frames"
    );
}

#[test]
fn ebml_laced_block_yields_one_frame_per_lace_entry() {
    let payloads = three_keyframes();
    let mut lacing = vec![0x02u8]; // frame_count_minus_one = 2
    push_vint(&mut lacing, payloads[0].len()); // first size, unsigned VINT
    lacing.extend_from_slice(&[0xBF]); // 63 - (2^6 - 1) = 0: the third size is implied
    let block = block_with(1, 0x06, &lacing, &frames_of(&payloads));

    let media = decode_media(&webm_with_blocks(1, &[block]), &MediaLimits::default())
        .expect("ebml laced webm");
    assert_eq!(
        media.video_frames.len(),
        3,
        "RFC 9559 §10.3.3: signed VINT size deltas describe the lace"
    );
}

#[test]
fn fixed_size_laced_block_yields_one_frame_per_lace_entry() {
    let payloads = three_keyframes();
    let block = block_with(1, 0x04, &[0x02u8], &frames_of(&payloads));

    let media = decode_media(&webm_with_blocks(1, &[block]), &MediaLimits::default())
        .expect("fixed-size laced webm");
    assert_eq!(
        media.video_frames.len(),
        3,
        "RFC 9559 §10.3.4: the lace size is (block_len - header_len) / frame_count"
    );
}

#[test]
fn ebml_lacing_head_past_payload_is_truncated() {
    // EBML lacing with a frame count but no size data at all.
    let block = block_with(1, 0x06, &[0x02u8], &[]);
    let error = decode_media(&webm_with_blocks(1, &[block]), &MediaLimits::default())
        .expect_err("missing EBML lace sizes");
    assert!(
        matches!(error, MediaError::Truncated(_)),
        "expected Truncated, got {error:?}"
    );
}

#[test]
fn xiph_lace_size_past_payload_is_truncated() {
    // Two frames: the first size decodes to 255 * 3 + 55 = 820 octets, but only four octets
    // of block payload are left after the lace head.
    let data = [0u8; 4];
    let lacing = [0x01u8, 0xFF, 0xFF, 0xFF, 0x37];
    let block = block_with(1, 0x02, &lacing, &[&data[..]]);
    let error = decode_media(&webm_with_blocks(1, &[block]), &MediaLimits::default())
        .expect_err("lace size overruns the block");
    assert!(
        matches!(error, MediaError::Truncated(_)),
        "expected Truncated, got {error:?}"
    );
}

#[test]
fn laced_frames_share_the_block_timestamp() {
    let payloads = three_keyframes();
    let block = block_with(1, 0x04, &[0x02u8], &frames_of(&payloads));
    let media = decode_media(&webm_with_blocks(1, &[block]), &MediaLimits::default())
        .expect("fixed-size laced webm");
    assert!(
        media
            .video_frames
            .iter()
            .all(|frame| frame.pts_secs.abs() < f64::EPSILON),
        "RFC 9559 §10.3.5: only the first laced frame carries the block timestamp"
    );
}
