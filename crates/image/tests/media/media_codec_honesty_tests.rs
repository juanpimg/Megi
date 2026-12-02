//! TDD tests for the `canPlayType()` honesty contract (WHATWG HTML §4.8.2 `canPlayType`,
//! §4.8.11 media elements): the engine must not claim a codec it cannot turn into PCM.

use megi_image::media::{AudioCodec, MediaLimits, can_play_type, decode_media, external};

#[test]
fn ogg_and_webm_audio_are_not_promised() {
    // No Opus/Vorbis PCM decoder exists: the Ogg demuxer only recovers container timing,
    // and the WebM demuxer ignores `A_OPUS`/`A_VORBIS` tracks entirely.
    assert_eq!(can_play_type("audio/ogg; codecs=opus"), "");
    assert_eq!(can_play_type("audio/ogg; codecs=vorbis"), "");
    assert_eq!(can_play_type("application/ogg"), "");
    let external_opus = if external::available() {
        "probably"
    } else {
        ""
    };
    assert_eq!(can_play_type("audio/webm; codecs=opus"), external_opus);
    assert_eq!(can_play_type("audio/webm"), "");
    // With ffmpeg the Opus track is decoded, so the authored resource is playable.
    assert_eq!(
        can_play_type("video/webm; codecs=\"vp8, opus\""),
        external_opus
    );
    // Unchanged: real decoders on both sides.
    assert_eq!(can_play_type("video/webm; codecs=\"vp8\""), "probably");
    assert_eq!(can_play_type("audio/wav"), "probably");
    assert_eq!(can_play_type("audio/flac"), "probably");
    assert_eq!(can_play_type("video/mp4"), "");
}

fn ogg_crc32(page: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in page {
        let mut r = crc ^ (u32::from(b) << 24);
        for _ in 0..8 {
            if (r & 0x8000_0000) != 0 {
                r = (r << 1) ^ 0x04c1_1db7;
            } else {
                r <<= 1;
            }
        }
        crc = r;
    }
    crc
}

fn build_ogg_page(flags: u8, granule: u64, serial: u32, seq: u32, packet: &[u8]) -> Vec<u8> {
    let mut lacing = Vec::new();
    let mut rem = packet.len();
    while rem >= 255 {
        lacing.push(255u8);
        rem -= 255;
    }
    lacing.push(rem as u8);
    let mut page = Vec::new();
    page.extend_from_slice(b"OggS");
    page.push(0);
    page.push(flags);
    page.extend_from_slice(&granule.to_le_bytes());
    page.extend_from_slice(&serial.to_le_bytes());
    page.extend_from_slice(&seq.to_le_bytes());
    page.extend_from_slice(&0u32.to_le_bytes());
    page.push(lacing.len() as u8);
    page.extend_from_slice(&lacing);
    page.extend_from_slice(packet);
    let crc = ogg_crc32(&page);
    page[22..26].copy_from_slice(&crc.to_le_bytes());
    page
}

#[test]
fn ogg_metadata_is_not_reported_as_decoded_audio() {
    // The container parses (duration, channels) but there are no PCM samples, which is what
    // `render::media` uses to decide `HTMLMediaElement.readyState` (WHATWG HTML §4.8.11).
    let mut opus_head = Vec::new();
    opus_head.extend_from_slice(b"OpusHead");
    opus_head.push(1);
    opus_head.push(2);
    opus_head.extend_from_slice(&312u16.to_le_bytes());
    opus_head.extend_from_slice(&48_000u32.to_le_bytes());
    opus_head.extend_from_slice(&0i16.to_le_bytes());
    opus_head.push(0);
    let mut ogg = build_ogg_page(0x02, 0, 1, 0, &opus_head);
    ogg.extend_from_slice(&build_ogg_page(0x04, 96_312, 1, 1, b"OpusTags"));

    let decoded = decode_media(&ogg, &MediaLimits::default()).expect("ogg container");
    let audio = decoded.audio.expect("audio track");
    assert_eq!(audio.codec, AudioCodec::Opus);
    assert!(
        audio.samples.is_empty(),
        "no Opus decoder: samples must stay empty, got {}",
        audio.samples.len()
    );
}

#[test]
fn h264_aac_mp4_decodes_when_external_available_and_honors_can_play_type() {
    let expected = if external::available() {
        "probably"
    } else {
        ""
    };
    assert_eq!(can_play_type("video/mp4; codecs=\"avc1,mp4a\""), expected);
    assert_eq!(can_play_type("audio/mp4; codecs=\"mp4a.40.2\""), expected);

    if !external::available() {
        return;
    }
    let tmp = std::env::temp_dir().join("megi_h264_aac_test.mp4");
    let status = std::process::Command::new("ffmpeg")
        .args([
            "-y",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=blue:s=32x24:d=0.25",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=0.25",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            tmp.to_str().expect("utf8 path"),
        ])
        .status();
    let Ok(st) = status else {
        return;
    };
    if !st.success() {
        return;
    }
    let bytes = std::fs::read(&tmp).expect("read generated mp4");
    let _ = std::fs::remove_file(&tmp);

    let decoded = decode_media(&bytes, &MediaLimits::default()).expect("decode h264/aac mp4");
    assert!(!decoded.video_frames.is_empty(), "expected H.264 frames");
    let audio = decoded.audio.expect("expected AAC audio track");
    assert!(!audio.samples.is_empty(), "expected decoded AAC PCM");
}
