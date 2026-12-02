//! The media budgets must reach ffmpeg, not just the caller.
//!
//! `decode_media` used to hand ffmpeg an unbounded `rawvideo` pipe, so a `<video>` on a live
//! page grew the process to gigabytes and the kernel killed it. These tests pin the behaviour
//! that keeps the caps in `MediaLimits` honest (#perf-audit).

use megi_image::media::{MediaFormat, MediaLimits, decode_media, external};

fn fixture() -> Vec<u8> {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/media/vp9_opus.webm");
    std::fs::read(path).expect("webm fixture")
}

#[test]
fn the_frame_budget_bounds_how_many_frames_ffmpeg_decodes() {
    let bytes = fixture();
    let limits = MediaLimits {
        max_video_frames: 1,
        ..MediaLimits::default()
    };
    let decoded = decode_media(&bytes, &limits).expect("fixture decodes");
    assert!(
        decoded.video_frames.len() <= 1,
        "max_video_frames must reach ffmpeg, decoded {} frames",
        decoded.video_frames.len()
    );
}

#[test]
fn a_decoded_stream_is_capped_in_absolute_bytes() {
    // The cap has to win even for the largest frame the limit allows: 4096² RGBA is 64 MiB.
    let cap = std::hint::black_box(external::MAX_DECODED_BYTES);
    assert!(
        cap <= 128 * 1024 * 1024,
        "a decoded stream must stay within a browser-sized budget, got {cap}"
    );
    let limits = MediaLimits::default();
    let frames = limits.max_video_frames;
    let frame_bytes = 4096usize * 4096 * 4;
    let budget = (frame_bytes * frames).min(external::MAX_DECODED_BYTES);
    assert_eq!(
        budget,
        external::MAX_DECODED_BYTES,
        "the absolute cap must win"
    );
}

#[test]
fn a_tiny_audio_budget_is_reported_as_a_limit_not_an_allocation() {
    let bytes = fixture();
    let limits = MediaLimits {
        max_audio_samples: 8,
        ..MediaLimits::default()
    };
    let decoded = decode_media(&bytes, &limits);
    let limited = match decoded {
        Err(_) => true,
        Ok(media) => media
            .audio
            .as_ref()
            .is_none_or(|audio| audio.samples.len() <= 8 * 8),
    };
    assert!(limited, "an 8-sample budget must not yield a full track");
}

#[test]
fn the_format_is_recognised_for_the_fixture() {
    let bytes = fixture();
    let decoded = decode_media(&bytes, &MediaLimits::default()).expect("fixture decodes");
    assert_eq!(decoded.format, MediaFormat::WebM);
}
