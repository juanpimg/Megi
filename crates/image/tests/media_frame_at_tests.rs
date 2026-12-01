//! TDD test for `DecodedMedia::frame_at`: the selected frame must never come from the future.
//!
//! Matroska stores frames in decode order (RFC 9559 §10: "Frames using references SHOULD be
//! stored in coding order … a consequence is that timestamps might not be consecutive"), so a
//! `video_frames` vector is not sorted by presentation time and a linear "last one that
//! parses" scan can hand back a frame whose PTS is later than the requested instant.

use megi_image::RgbaImage;
use megi_image::media::{DecodedMedia, MediaFormat, VideoFrame};

fn frame_at_pts(pts_secs: f64) -> VideoFrame {
    VideoFrame {
        pts_secs,
        keyframe: true,
        image: RgbaImage::new(1, 1, vec![0, 0, 0, 255]).expect("1x1 rgba"),
    }
}

fn media(pts: &[f64]) -> DecodedMedia {
    DecodedMedia {
        format: MediaFormat::WebM,
        duration_secs: 10.0,
        video_codec: None,
        video_width: 1,
        video_height: 1,
        video_frames: pts.iter().copied().map(frame_at_pts).collect(),
        audio: None,
    }
}

#[test]
fn frame_at_never_returns_a_future_frame() {
    // Decode order: a keyframe that presents at 5 s before one that presents at 0 s.
    let decoded = media(&[5.0, 0.0]);

    let selected = decoded.frame_at(1.0).expect("a frame at 1 s");
    assert!(
        selected.pts_secs <= 1.0,
        "selected a future frame: pts {} > 1.0",
        selected.pts_secs
    );
    assert_eq!(selected.pts_secs, 0.0);
}

#[test]
fn frame_at_before_the_first_frame_returns_the_earliest_frame() {
    let decoded = media(&[5.0, 0.0]);
    let selected = decoded
        .frame_at(-1.0)
        .expect("clamped to the earliest frame");
    assert_eq!(selected.pts_secs, 0.0);
    assert_eq!(decoded.frame_at(f64::NAN).map(|f| f.pts_secs), Some(0.0));
}

#[test]
fn frame_at_after_the_last_frame_returns_the_latest_frame() {
    let decoded = media(&[5.0, 0.0]);
    let selected = decoded.frame_at(9.0).expect("latest frame");
    assert_eq!(selected.pts_secs, 5.0);
}

#[test]
fn frame_at_on_sorted_frames_selects_the_active_one() {
    let decoded = media(&[0.0, 1.0, 2.0]);
    assert_eq!(decoded.frame_at(1.5).map(|f| f.pts_secs), Some(1.0));
    assert_eq!(decoded.frame_at(1.0).map(|f| f.pts_secs), Some(1.0));
}
