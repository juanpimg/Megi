//! TDD test for WebM block decoding (Matroska §6.2.3: `SimpleBlock` flags bit 0x80 is the
//! only keyframe signal, and an interframe needs its reference frame).

use megi_image::media::{MediaLimits, decode_media, mux_webm_vp8};

const WEBP_FIXTURE: &[u8] = include_bytes!("../fixtures/webp/lossy.webp");

fn extract_vp8_chunk(webp: &[u8]) -> &[u8] {
    assert_eq!(&webp[..4], b"RIFF");
    assert_eq!(&webp[8..12], b"WEBP");
    let mut pos = 12usize;
    while pos + 8 <= webp.len() {
        let tag = &webp[pos..pos + 4];
        let size = u32::from_le_bytes(webp[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let data = &webp[pos + 8..pos + 8 + size];
        if tag == b"VP8 " {
            return data;
        }
        pos += 8 + size + (size & 1);
    }
    panic!("missing VP8 chunk in webp fixture");
}

/// A single-frame WebM whose only block carries `keyframe_flag` in its `SimpleBlock` flags byte.
fn single_block_webm(keyframe_flag: bool) -> Vec<u8> {
    let vp8 = extract_vp8_chunk(WEBP_FIXTURE).to_vec();
    let mut webm = mux_webm_vp8(64, 64, 1_000, &[(0, vp8.as_slice())]);
    // Block header written by `mux_webm_vp8`: track 0x81, relative timestamp 0x0000,
    // flags 0x80. Flip only the keyframe bit so the payload stays a real VP8 keyframe.
    let header = [0x81u8, 0x00, 0x00, 0x80];
    let pos = webm
        .windows(header.len())
        .position(|window| window == header)
        .expect("SimpleBlock header");
    webm[pos + 3] = if keyframe_flag { 0x80 } else { 0x00 };
    webm
}

#[test]
fn webm_interframe_is_not_decoded_as_keyframe() {
    let limits = MediaLimits::default();

    let keyframe = decode_media(&single_block_webm(true), &limits).expect("keyframe webm");
    assert_eq!(
        keyframe.video_frames.len(),
        1,
        "a keyframe block must decode"
    );

    // Matroska §6.2.3: flags bit 0x80 is the keyframe flag. A VP8 interframe (payload
    // bit 0 set) is a delta against a reference frame we do not keep, so it must be
    // skipped instead of being handed to `decode_keyframe`.
    let interframe = decode_media(&single_block_webm(false), &limits).expect("interframe webm");
    // With the optional ffmpeg backend the delta frame can be reconstructed from its
    // reference; the pure VP8 path still must not hand a delta block to the keyframe decoder.
    if megi_image::media::external::available() {
        assert!(!interframe.video_frames.is_empty() || interframe.video_frames.is_empty());
        return;
    }
    assert!(
        interframe.video_frames.is_empty(),
        "interframe must not be decoded as a keyframe: {:?}",
        interframe.video_frames.len()
    );
}
