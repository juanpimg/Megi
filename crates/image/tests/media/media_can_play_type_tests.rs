//! TDD tests for the honest `canPlayType` table (WHATWG HTML §4.8.2, §4.8.11).
//!
//! The return value describes the *resource as authored*: a WebM whose audio track is Opus
//! would play silent here (no Opus decoder, and the demuxer drops the audio track), which is
//! not the resource the type string names, so the honest answer is `""` (not supported) and
//! not `"maybe"`.

use megi_image::media::{can_play_type, external};

#[test]
fn webm_codecs_without_an_in_tree_decoder_are_honest() {
    if external::available() {
        assert_eq!(
            can_play_type("video/webm; codecs=\"vp8, opus\""),
            "probably"
        );
        assert_eq!(
            can_play_type("video/webm; codecs=\"vp8, vorbis\""),
            "probably"
        );
        assert_eq!(can_play_type("video/webm; codecs=\"vp9\""), "probably");
        assert_eq!(
            can_play_type("video/webm; codecs=\"av01.0.05M.08\""),
            "probably"
        );
        // H.264 is not a valid WebM video codec even with ffmpeg available.
        assert_eq!(can_play_type("video/webm; codecs=\"avc1.42E01E\""), "");
    } else {
        assert_eq!(can_play_type("video/webm; codecs=\"vp8, opus\""), "");
        assert_eq!(can_play_type("video/webm; codecs=\"vp8, vorbis\""), "");
        assert_eq!(can_play_type("video/webm; codecs=\"vp9\""), "");
        assert_eq!(can_play_type("video/webm; codecs=\"av01.0.05M.08\""), "");
        assert_eq!(can_play_type("video/webm; codecs=\"avc1.42E01E\""), "");
    }
}

#[test]
fn webm_vp8_profile_suffix_names_the_same_decoder() {
    // RFC 6381 §3.3: `vp8.nn` is VP8 plus a profile suffix; the engine decodes VP8 bitstreams,
    // so both spellings must answer the same way (the JS mirror already normalises the token).
    assert_eq!(can_play_type("video/webm; codecs=\"vp8.0\""), "probably");
    assert_eq!(can_play_type("video/webm; codecs=vp8"), "probably");
    assert_eq!(can_play_type("video/webm; codecs=\"VP8\""), "probably");
}

#[test]
fn webm_without_a_codecs_parameter_stays_maybe() {
    // No codec list: the confidence cannot be raised above "maybe" (WHATWG HTML §4.8.2).
    assert_eq!(can_play_type("video/webm"), "maybe");
    assert_eq!(can_play_type("video/webm; codecs=\"\""), "maybe");
}

#[test]
fn audio_and_container_tables_are_unchanged() {
    assert_eq!(can_play_type("audio/wav"), "probably");
    let external_opus = if external::available() {
        "probably"
    } else {
        ""
    };
    assert_eq!(can_play_type("audio/webm; codecs=opus"), external_opus);
    assert_eq!(can_play_type("audio/ogg; codecs=vorbis"), "");
    assert_eq!(can_play_type("video/mp4"), "");
}
