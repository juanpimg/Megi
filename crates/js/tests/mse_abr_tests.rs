//! TDD tests for Task 9: ABR quality/codec switch with `SourceBuffer.changeType`.

#![cfg(feature = "js")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use megi_html::parse_document;
use megi_js::runtime::JsRuntime;
use megi_js::{DecodedMediaView, MediaFrameView};

#[test]
fn source_buffer_change_type_switches_representation_preserving_playback_continuity() {
    let mut rt = JsRuntime::new().expect("runtime");
    let doc = parse_document(
        "<!doctype html><html><body><video id='v'></video></body></html>",
        false,
    );
    let node = doc
        .descendants(doc.root())
        .find(|&id| {
            doc.try_node(id)
                .and_then(|n| n.as_element())
                .is_some_and(|e| e.local_name == "video")
        })
        .expect("video node");
    *rt.document_mut() = doc;

    let call = Arc::new(AtomicUsize::new(0));
    let call_cb = Arc::clone(&call);
    rt.set_media_decode_provider(Arc::new(move |bytes, mime| {
        let idx = call_cb.fetch_add(1, Ordering::Relaxed);
        if idx == 0 {
            assert_eq!(bytes, &[0x1A, 0x45, 0xDF, 0xA3, 1, 2]);
            Ok(DecodedMediaView {
                duration_secs: 1.0,
                width: 4,
                height: 4,
                frames: vec![MediaFrameView {
                    pts_secs: 0.0,
                    width: 4,
                    height: 4,
                    rgba: [255, 0, 0, 255].repeat(16),
                }],
                sample_rate: 8_000,
                channels: 1,
                pcm: vec![0.25; 80],
            })
        } else {
            // After changeType, `_appended` must contain ONLY the new segment bytes.
            assert_eq!(bytes, &[0x1A, 0x45, 0xDF, 0xA3, 9, 8]);
            assert!(mime.contains("vp09") || mime.contains("av01"), "{mime}");
            Ok(DecodedMediaView {
                duration_secs: 1.0,
                width: 8,
                height: 8,
                frames: vec![MediaFrameView {
                    pts_secs: 0.0,
                    width: 8,
                    height: 8,
                    rgba: [0, 255, 0, 255].repeat(64),
                }],
                sample_rate: 8_000,
                channels: 1,
                pcm: vec![0.5; 80],
            })
        }
    }));

    rt.eval(
        r#"
        (function () {
          globalThis.__abrEndedCount = 0;
          var v = document.getElementById('v');
          var ms = new MediaSource();
          globalThis.__v = v;
          globalThis.__ms = ms;
          ms.addEventListener('sourceended', function () { globalThis.__abrEndedCount++; });
          ms.addEventListener('sourceopen', function () {
            var sb = ms.addSourceBuffer('video/webm; codecs="vp8"');
            globalThis.__sb = sb;
            sb.appendBuffer(new Uint8Array([0x1A, 0x45, 0xDF, 0xA3, 1, 2]));
          });
          v.srcObject = ms;
        })();
        "#,
        "abr_init.js",
    )
    .expect("init");
    rt.run_microtasks().expect("after first seg");

    rt.eval(
        r#"
        globalThis.__v.currentTime = 1.0;
        globalThis.__sb.changeType('video/webm; codecs="vp09.00.10.08"');
        globalThis.__sb.timestampOffset = 1.0;
        globalThis.__sb.appendBuffer(new Uint8Array([0x1A, 0x45, 0xDF, 0xA3, 9, 8]));
        "#,
        "abr_switch.js",
    )
    .expect("switch");
    rt.run_microtasks().expect("after second seg");

    let out = rt
        .eval(
            r#"
            JSON.stringify({
              t: globalThis.__v.currentTime,
              w: globalThis.__v.videoWidth,
              endedCount: globalThis.__abrEndedCount,
              readyState: globalThis.__ms.readyState,
              bufStart: globalThis.__sb.buffered.start(0),
              bufEnd: globalThis.__sb.buffered.end(0),
            })
            "#,
            "abr_check.js",
        )
        .expect("check");
    assert!(out.contains("\"t\":1"), "{out}");
    assert!(out.contains("\"w\":8"), "{out}");
    assert!(out.contains("\"endedCount\":0"), "{out}");
    assert!(out.contains("\"readyState\":\"open\""), "{out}");
    assert!(out.contains("\"bufStart\":0"), "{out}");
    assert!(out.contains("\"bufEnd\":2"), "{out}");

    let store = rt.mse_media();
    assert_eq!(store.frame_at(node, 0.5).expect("old frame").width, 4);
    let new_frame = store.frame_at(node, 1.2).expect("new frame");
    assert_eq!(new_frame.width, 8);
    assert_eq!(new_frame.rgba[0..4], [0, 255, 0, 255]);
    assert_eq!(store.drain_pcm(node, 0.0, 0.02).len(), 160);
}
