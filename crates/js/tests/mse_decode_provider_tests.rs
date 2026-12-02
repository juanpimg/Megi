//! TDD tests for `MediaDecodeProvider` injection on `JsRuntime` / `Host` (YouTube plan Task 1).

#![cfg(feature = "js")]

use std::sync::Arc;

use megi_js::{DecodedMediaView, JsRuntime, MediaDecodeProvider, MediaFrameView};

fn red_2x2_provider() -> MediaDecodeProvider {
    Arc::new(|bytes, mime| {
        if bytes.is_empty() {
            return Err("empty payload".to_owned());
        }
        if mime != "video/webm" {
            return Err(format!("unsupported mime: {mime}"));
        }
        Ok(DecodedMediaView {
            duration_secs: 1.0,
            width: 2,
            height: 2,
            frames: vec![MediaFrameView {
                pts_secs: 0.0,
                width: 2,
                height: 2,
                rgba: [255, 0, 0, 255].repeat(4),
            }],
            sample_rate: 48_000,
            channels: 1,
            pcm: vec![0.5, -0.5],
        })
    })
}

#[test]
fn decode_media_returns_none_without_provider_and_delegates_when_installed() {
    let mut rt = JsRuntime::new().expect("runtime");
    assert!(rt.decode_media(b"x", "video/webm").is_none());

    rt.set_media_decode_provider(red_2x2_provider());

    let view = rt
        .decode_media(b"x", "video/webm")
        .expect("provider installed")
        .expect("decode succeeds");
    assert_eq!(view.width, 2);
    assert_eq!(view.height, 2);
    assert_eq!(view.duration_secs, 1.0);
    assert_eq!(view.frames.len(), 1);
    assert_eq!(view.frames[0].rgba, [255, 0, 0, 255].repeat(4));
    assert_eq!(view.sample_rate, 48_000);
    assert_eq!(view.channels, 1);
    assert_eq!(view.pcm, vec![0.5, -0.5]);

    let err = rt
        .decode_media(b"", "video/webm")
        .expect("provider installed")
        .expect_err("empty payload rejected");
    assert_eq!(err, "empty payload");
}
