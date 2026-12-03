//! TDD: MSE frame timestamps must come from the segment's `tfdt`/`trun`
//! timeline, not from the decoder's synthetic `index / fps` positions.
//! YouTube A/V drift budget is 50 ms; synthetic PTS cannot meet it.

#![cfg(feature = "js")]

use std::sync::Arc;
use std::time::Duration;

use megi_html::parse_document;
use megi_js::runtime::JsRuntime;
use megi_js::{DecodedMediaView, MediaFrameView};

fn video_node(doc: &megi_core::Document) -> megi_core::NodeId {
    doc.descendants(doc.root())
        .find(|&id| {
            doc.try_node(id)
                .and_then(|n| n.as_element())
                .is_some_and(|e| e.local_name == "video")
        })
        .expect("video node")
}

#[test]
fn mse_frames_use_tfdt_segment_start_as_pts_basis() {
    let mut rt = JsRuntime::new().expect("runtime");
    rt.set_media_decode_provider(Arc::new(|_bytes, _mime| {
        Ok(DecodedMediaView {
            duration_secs: 0.5,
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
                    pts_secs: 0.25,
                    width: 2,
                    height: 2,
                    rgba: [0, 0, 255, 255].repeat(4),
                },
            ],
            sample_rate: 0,
            channels: 0,
            pcm: Vec::new(),
        })
    }));
    let doc = parse_document(
        "<!doctype html><html><body><video id='v'></video></body></html>",
        false,
    );
    let node = video_node(&doc);
    *rt.document_mut() = doc;

    rt.eval(
        r#"
        (function () {
          function u32be(n) {
            return [(n >>> 24) & 255, (n >>> 16) & 255, (n >>> 8) & 255, n & 255];
          }
          function box(tag, payload) {
            return u32be(8 + payload.length).concat([
              tag.charCodeAt(0), tag.charCodeAt(1), tag.charCodeAt(2), tag.charCodeAt(3)
            ]).concat(payload);
          }
          function fullbox(tag, version, flags, payload) {
            return box(tag, [version & 255, (flags >>> 16) & 255, (flags >>> 8) & 255, flags & 255].concat(payload));
          }
          var ftyp = box('ftyp', [0x69,0x73,0x6f,0x35,0,0,0,0,0x69,0x73,0x6f,0x35]);
          var mvhd = fullbox('mvhd', 0, 0, u32be(0).concat(u32be(0)).concat(u32be(1000)).concat(u32be(4000)));
          var mdhd = fullbox('mdhd', 0, 0, u32be(0).concat(u32be(0)).concat(u32be(1000)).concat(u32be(4000)));
          var moov = box('moov', mvhd.concat(box('trak', box('mdia', mdhd))));
          globalThis.__tsInit = new Uint8Array(ftyp.concat(moov));

          var tfhd = fullbox('tfhd', 0, 0x020000, u32be(1));
          var tfdt = fullbox('tfdt', 0, 0, u32be(2000)); // 2.000 s decode time
          var trun = fullbox('trun', 0, 0x000100, u32be(1).concat(u32be(250))); // 0.250 s sample
          var moof = box('moof', box('traf', tfhd.concat(tfdt).concat(trun)));
          var mdat = box('mdat', [1, 2, 3, 4]);
          globalThis.__tsSeg = new Uint8Array(moof.concat(mdat));

          var v = document.getElementById('v');
          var ms = new MediaSource();
          v.src = URL.createObjectURL(ms);
          globalThis.__tsMs = ms;
          ms.addEventListener('sourceopen', function () {
            globalThis.__tsSb = ms.addSourceBuffer('video/mp4; codecs="avc1.42E01E"');
          });
        })();
        "#,
        "mse_real_timestamp_setup.js",
    )
    .expect("setup");
    rt.advance(Duration::from_millis(1)).expect("advance setup");
    rt.run_microtasks().expect("microtasks setup");

    for name in ["__tsInit", "__tsSeg"] {
        let script = format!("globalThis.__tsSb.appendBuffer(globalThis.{name});");
        rt.eval(&script, "mse_real_timestamp_append.js")
            .expect("append");
        rt.advance(Duration::from_millis(1))
            .expect("advance append");
        rt.run_microtasks().expect("microtasks append");
    }

    let meta = rt.mse_media().metadata(node).expect("mse metadata");
    assert!(
        (meta.duration - 2.5).abs() < 1e-3,
        "buffered range must follow tfdt/trun: {:?}",
        meta
    );
    let store = rt.mse_media();
    let first = store.frame_at(node, 2.05).expect("frame at tfdt time");
    assert_eq!(first.rgba, [255, 0, 0, 255].repeat(4));
    let second = store
        .frame_at(node, 2.30)
        .expect("second frame after 0.25 s sample");
    assert_eq!(second.rgba, [0, 0, 255, 255].repeat(4));
}
