//! TDD tests for `MseMediaStore` per-element frames, PCM, and HTMLMediaElement metadata (Task 3).

#![cfg(feature = "js")]

use std::sync::Arc;

use megi_html::parse_document;
use megi_js::runtime::JsRuntime;
use megi_js::{DecodedMediaView, MediaFrameView, MseMediaStore, MseSourceData};

#[test]
fn mse_store_unit_attach_frame_pcm_and_detach() {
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

    let mut store = MseMediaStore::default();
    assert!(store.metadata(node).is_none());

    store.attach(
        node,
        MseSourceData {
            current_src: "blob:megi/mse-1".to_owned(),
            duration_secs: 2.0,
            width: 2,
            height: 2,
            frames: vec![
                MediaFrameView {
                    pts_secs: 0.0,
                    width: 2,
                    height: 2,
                    rgba: [255, 0, 0, 255].repeat(4),
                },
                MediaFrameView {
                    pts_secs: 1.0,
                    width: 2,
                    height: 2,
                    rgba: [0, 0, 255, 255].repeat(4),
                },
            ],
            sample_rate: 4,
            channels: 1,
            pcm: vec![0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8],
            buffered: vec![(0.0, 2.0)],
        },
    );

    let meta = store.metadata(node).expect("metadata present");
    assert_eq!(meta.video_width, 2);
    assert_eq!(meta.video_height, 2);
    assert_eq!(meta.duration, 2.0);
    assert_eq!(meta.ready_state, 4);

    assert_eq!(
        store.frame_at(node, 0.4).expect("t=0.4").rgba,
        [255, 0, 0, 255].repeat(4)
    );
    assert_eq!(
        store.frame_at(node, 1.2).expect("t=1.2").rgba,
        [0, 0, 255, 255].repeat(4)
    );
    assert_eq!(store.pcm_since(node, 1.0), &[0.5, 0.6, 0.7, 0.8]);
    assert_eq!(store.drain_pcm(node, 0.5, 1.5), vec![0.3, 0.4, 0.5, 0.6]);

    store.detach(node);
    assert!(store.metadata(node).is_none());
    assert!(store.frame_at(node, 0.0).is_none());
}

#[test]
fn video_element_reads_dimensions_duration_and_frames_from_mse_store() {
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

    rt.set_media_decode_provider(Arc::new(|_bytes, _mime| {
        Ok(DecodedMediaView {
            duration_secs: 1.5,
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
    }));

    rt.eval(
        r#"
        (function () {
          var v = document.getElementById('v');
          var ms = new MediaSource();
          globalThis.__v = v;
          globalThis.__ms = ms;
          ms.addEventListener('sourceopen', function () {
            var sb = ms.addSourceBuffer('video/webm; codecs="vp9, opus"');
            sb.appendBuffer(new Uint8Array([0x1A, 0x45, 0xDF, 0xA3, 1, 2, 3]));
          });
          v.srcObject = ms;
        })();
        "#,
        "mse_store_attach.js",
    )
    .expect("attach");
    rt.run_microtasks().expect("microtasks");

    let stats = rt
        .eval(
            "JSON.stringify({ w: globalThis.__v.videoWidth, h: globalThis.__v.videoHeight, d: globalThis.__v.duration, r: globalThis.__v.readyState })",
            "mse_store_read.js",
        )
        .expect("read");
    assert!(stats.contains("\"w\":2"), "{stats}");
    assert!(stats.contains("\"h\":2"), "{stats}");
    assert!(stats.contains("\"d\":1.5"), "{stats}");
    assert!(stats.contains("\"r\":4"), "{stats}");

    let store = rt.mse_media();
    let frame = store.frame_at(node, 0.0).expect("stored red frame");
    assert_eq!(frame.rgba, [255, 0, 0, 255].repeat(4));

    rt.eval("globalThis.__v.srcObject = null;", "mse_detach.js")
        .expect("detach");
    assert!(rt.mse_media().metadata(node).is_none());
    let after = rt
        .eval("String(globalThis.__v.videoWidth)", "after_detach.js")
        .expect("after");
    assert_eq!(after, "0");
}
