//! YT-1 TDD tests for ISO BMFF fMP4 (DASH) demuxing and MSE `StreamingMediaBuffer`.

use megi_image::media::fmp4::{build_test_fmp4_init, build_test_fmp4_media_segment, parse_fmp4};
use megi_image::media::stream::{StreamingMediaBuffer, supports_mse_mime};
use megi_image::media::{MediaError, MediaFormat, MediaLimits, detect_media_format};

#[test]
fn detects_isobmff_mp4_dash_brands() {
    assert_eq!(
        detect_media_format(b"\x00\x00\x00\x18ftypdash\x00\x00\x00\x00iso5"),
        MediaFormat::Mp4
    );
    assert_eq!(
        detect_media_format(b"\x00\x00\x00\x18ftypiso5\x00\x00\x00\x00iso6"),
        MediaFormat::Mp4
    );
    assert_eq!(
        detect_media_format(b"\x00\x00\x00\x18ftypmp42\x00\x00\x00\x00isom"),
        MediaFormat::Mp4
    );
}

#[test]
fn parses_fmp4_init_and_media_segments_extracting_codec_timescale_and_samples() {
    let init = build_test_fmp4_init(1, 1000, b"av01", 1280, 720);
    let parsed_init = parse_fmp4(&init, &MediaLimits::default()).expect("parse init");
    assert_eq!(parsed_init.tracks().len(), 1);
    let trk = &parsed_init.tracks()[0];
    assert_eq!(trk.track_id(), 1);
    assert_eq!(trk.timescale(), 1000);
    assert_eq!(trk.codec_fourcc(), *b"av01");

    let seg1 = build_test_fmp4_media_segment(
        1,
        0,
        &[(500, b"keyframe-0", true), (500, b"inter-1", false)],
    );
    let parsed_seg = parse_fmp4(&seg1, &MediaLimits::default()).expect("parse media segment");
    assert_eq!(parsed_seg.fragments().len(), 1);
    let frag = &parsed_seg.fragments()[0];
    assert_eq!(frag.track_id(), 1);
    assert_eq!(frag.base_decode_time(), 0);
    assert_eq!(frag.samples().len(), 2);
    assert!(frag.samples()[0].keyframe());
    assert!(!frag.samples()[1].keyframe());
    assert_eq!(frag.samples()[0].data(), b"keyframe-0");
    assert_eq!(frag.samples()[1].data(), b"inter-1");
}

#[test]
fn streaming_media_buffer_tracks_merged_buffered_ranges_remove_and_caps() {
    let mut buf = StreamingMediaBuffer::new(MediaLimits::default());
    let init = build_test_fmp4_init(1, 1000, b"vp09", 1920, 1080);
    buf.append_segment(&init).expect("append init");
    assert!(buf.buffered_ranges().is_empty());

    let seg1 = build_test_fmp4_media_segment(1, 0, &[(500, b"f0", true), (500, b"f1", false)]);
    let seg2 = build_test_fmp4_media_segment(1, 1000, &[(500, b"f2", true), (500, b"f3", false)]);
    buf.append_segment(&seg1).expect("append seg1");
    buf.append_segment(&seg2).expect("append seg2");
    assert_eq!(buf.buffered_ranges(), vec![(0.0, 2.0)]);
    assert!((buf.duration_secs() - 2.0).abs() < 1e-6);

    let sample = buf.sample_at(1.25).expect("sample in second segment");
    assert_eq!(sample.data(), b"f2");

    // Non-contiguous gap `[4.0, 5.0]` stays distinct until filled
    let seg4 = build_test_fmp4_media_segment(1, 4000, &[(1000, b"f4", true)]);
    buf.append_segment(&seg4).expect("append seg4");
    assert_eq!(buf.buffered_ranges(), vec![(0.0, 2.0), (4.0, 5.0)]);

    buf.remove_range(0.5, 1.5);
    assert_eq!(
        buf.buffered_ranges(),
        vec![(0.0, 0.5), (1.5, 2.0), (4.0, 5.0)]
    );

    let mut capped = StreamingMediaBuffer::new(MediaLimits {
        max_input_bytes: 32,
        ..MediaLimits::default()
    });
    assert!(matches!(
        capped.append_segment(&seg1),
        Err(MediaError::LimitExceeded { .. })
    ));

    assert!(supports_mse_mime("video/mp4; codecs=\"av01.0.04M.08\""));
    assert!(supports_mse_mime("video/webm; codecs=\"vp9\""));
    assert!(supports_mse_mime("audio/webm; codecs=\"opus\""));
    assert!(!supports_mse_mime("video/unknown"));
}
