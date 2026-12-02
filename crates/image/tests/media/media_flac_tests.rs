//! FLAC container and decoder tests, split out of `media_tests` when that file
//! crossed the 500-line architecture budget (AGENTS.md §4).

use megi_image::media::{MediaError, MediaLimits, decode_media};

use crate::media_tests::flac_stream;

#[test]
fn flac_rejects_partition_order_smaller_than_predictor_order() {
    let bytes = flac_stream(16, |w| {
        w.put(12 << 1, 8); // subframe: fixed predictor, order 4
        for _ in 0..4 {
            w.put_signed(0, 16); // warm-up samples
        }
        w.put(0b00, 2); // residual: partitioned Rice, 4-bit parameters
        w.put(4, 4); // partition order 4 -> 1 sample per partition, below order
    });
    let err = decode_media(&bytes, &MediaLimits::default()).unwrap_err();
    assert_eq!(
        err,
        MediaError::InvalidContainer("FLAC residual partition order"),
        "(block size >> partition order) must exceed the predictor order"
    );
}

/// RFC 9639 §9.2.7, Table 23: residual coding methods 0b10 and 0b11 are reserved.
/// They must be rejected, not read as if they were 5-bit Rice parameters.
#[test]
fn flac_rejects_reserved_residual_coding_method() {
    let bytes = flac_stream(16, |w| {
        w.put(8 << 1, 8); // subframe: fixed predictor, order 0
        w.put(0b10, 2); // reserved coding method
        w.put(0, 4); // partition order 0
        w.put(0, 5); // 5-bit Rice parameter 0, as if the method were 0b01
        for _ in 0..16 {
            w.put(1, 1); // folded residual 0
        }
    });
    let err = decode_media(&bytes, &MediaLimits::default()).unwrap_err();
    assert_eq!(
        err,
        MediaError::InvalidContainer("reserved FLAC residual coding method")
    );
}

/// RFC 9639 §9.2.6 and Table 1 (Appendix B.4): the LPC prediction right shift MUST
/// NOT be negative. Folding it to 0 doubles the predictor instead of rejecting the
/// frame, so surviving frames decode to silently wrong samples.
#[test]
fn flac_rejects_negative_lpc_shift() {
    let bytes = flac_stream(16, |w| {
        w.put(32 << 1, 8); // subframe: LPC, order 1
        w.put_signed(1, 16); // warm-up sample
        w.put(2, 4); // predictor coefficient precision: 3 bits
        w.put_signed(-1, 5); // negative prediction right shift
        w.put_signed(2, 3); // predictor coefficient 2
        w.put(0b00, 2); // residual: partitioned Rice, 4-bit parameters
        w.put(0, 4); // partition order 0
        w.put(0, 4); // Rice parameter 0
        for _ in 0..15 {
            w.put(1, 1); // folded residual 0
        }
    });
    let err = decode_media(&bytes, &MediaLimits::default()).unwrap_err();
    assert_eq!(err, MediaError::InvalidContainer("FLAC LPC negative shift"));
}

/// Truncated and mutated FLAC input must never panic the decoder; the same sweep
/// shape as `every_truncation_of_a_png_is_an_error_and_never_panics` in
/// `tests/decode.rs`.
#[test]
fn truncated_and_mutated_flac_streams_never_panic() {
    let valid = flac_stream(16, |w| {
        w.put(33 << 1, 8); // subframe: LPC, order 2
        w.put_signed(1, 16); // warm-up sample
        w.put_signed(1, 16); // warm-up sample
        w.put(2, 4); // coefficient precision: 3 bits
        w.put_signed(0, 5); // shift 0
        w.put_signed(1, 3); // coefficients 1 and 1: Fibonacci growth, still in range
        w.put_signed(1, 3);
        w.put(0b00, 2);
        w.put(0, 4);
        w.put(0, 4);
        for _ in 0..14 {
            w.put(1, 1);
        }
    });
    let limits = MediaLimits::default();
    let decoded = decode_media(&valid, &limits).expect("valid lpc frame");
    assert_eq!(decoded.audio.unwrap().samples.len(), 16);

    for end in 0..=valid.len() {
        let _ = decode_media(&valid[..end], &limits);
    }
    let mut state = 0x5eed_1234_9abc_def0u64;
    for _ in 0..200 {
        let mut mutated = valid.clone();
        for _ in 0..2 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = (state >> 33) as usize % mutated.len();
            mutated[at] ^= (state >> 17) as u8;
        }
        let cut = (state >> 40) as usize % mutated.len();
        let _ = decode_media(&mutated[..cut], &limits);
        let _ = decode_media(&mutated, &limits);
    }
}

#[test]
fn ffmpeg_decodes_vp9_opus_webm_into_frames_and_pcm() {
    if !megi_image::media::external::available() {
        eprintln!("skipping: system ffmpeg/ffprobe are not installed");
        return;
    }
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/media/vp9_opus.webm");
    let bytes = std::fs::read(&path).expect("vp9/opus fixture");
    let decoded =
        megi_image::media::decode_media(&bytes, &megi_image::media::MediaLimits::default())
            .expect("ffmpeg decode");
    assert_eq!(
        decoded.video_codec,
        Some(megi_image::media::VideoCodec::Vp9)
    );
    assert_eq!((decoded.video_width, decoded.video_height), (160, 120));
    assert!(
        decoded.video_frames.len() >= 2,
        "decoded {} frames",
        decoded.video_frames.len()
    );
    assert_eq!(decoded.video_frames[0].image.dimensions(), (160, 120));
    let audio = decoded.audio.expect("opus audio track");
    assert_eq!(audio.codec, megi_image::media::AudioCodec::Opus);
    assert!(
        !audio.samples.is_empty(),
        "decoded {} PCM samples",
        audio.samples.len()
    );
    assert!(audio.duration_secs > 0.0);
}
