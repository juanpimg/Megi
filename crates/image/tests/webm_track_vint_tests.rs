//! TDD test for the block track number: RFC 9559 §10.1 says it is a plain EBML VINT
//! (unsigned `VINT_DATA`, RFC 8794 §4.3). The *signed* VINT bias belongs to EBML lace size
//! deltas (§10.3.3) only; applying it here would turn track 1 (spelled with the two-octet VINT
//! `0x40 0x01`) into `1 - (2^13 - 1)` and drop every frame as "another track".

mod common;

use common::{vp8_keyframe, webm_with_blocks};
use megi_image::media::{MediaLimits, decode_media};

#[test]
fn block_track_number_ignores_the_signed_vint_bias() {
    let payload = vp8_keyframe();
    let mut block = vec![0x40u8, 0x01, 0x00, 0x00, 0x80];
    block.extend_from_slice(&payload);

    let media = decode_media(&webm_with_blocks(1, &[block]), &MediaLimits::default())
        .expect("webm with a two-octet track VINT");
    assert_eq!(
        media.video_frames.len(),
        1,
        "track 1 spelled with two VINT octets is still track 1"
    );
}
