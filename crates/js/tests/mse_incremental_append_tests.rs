//! TDD: `SourceBuffer.appendBuffer` must feed the decoder the init segment plus
//! the *current* media segment, not the whole append history (O(n²) growth and
//! the 32 MiB `MediaLimits` ceiling on long YouTube sessions).

#![cfg(feature = "js")]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use megi_html::parse_document;
use megi_js::runtime::JsRuntime;

#[test]
fn mse_append_buffer_does_not_redecode_the_whole_history() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let recorder = Arc::clone(&seen);

    let mut rt = JsRuntime::new().expect("runtime");
    rt.set_media_decode_provider(Arc::new(move |bytes, _mime| {
        recorder.lock().expect("lock").push(bytes.len());
        Err("synthetic ISO-BMFF segment has no real frames".to_owned())
    }));
    *rt.document_mut() = parse_document(
        "<!doctype html><html><body><video id='v'></video></body></html>",
        false,
    );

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
          globalThis.__incInit = new Uint8Array(ftyp.concat(moov));
          globalThis.__incInitLen = globalThis.__incInit.length;

          function media(fill, ticks) {
            var tfhd = fullbox('tfhd', 0, 0x020000, u32be(1));
            var tfdt = fullbox('tfdt', 0, 0, u32be(ticks));
            var trun = fullbox('trun', 0, 0x000100, u32be(1).concat(u32be(2000)));
            var moof = box('moof', box('traf', tfhd.concat(tfdt).concat(trun)));
            var mdat = box('mdat', [fill, fill, fill, fill]);
            return new Uint8Array(moof.concat(mdat));
          }
          globalThis.__incSeg1 = media(1, 0);
          globalThis.__incSeg2 = media(2, 2000);

          var v = document.getElementById('v');
          var ms = new MediaSource();
          v.src = URL.createObjectURL(ms);
          globalThis.__incMs = ms;
          ms.addEventListener('sourceopen', function () {
            globalThis.__incSb = ms.addSourceBuffer('video/mp4; codecs="avc1.42E01E"');
          });
        })();
        "#,
        "mse_incremental_setup.js",
    )
    .expect("setup");

    rt.advance(Duration::from_millis(1)).expect("advance setup");
    rt.run_microtasks().expect("microtasks setup");

    for name in ["__incInit", "__incSeg1", "__incSeg2"] {
        let script = format!("globalThis.__incSb.appendBuffer(globalThis.{name});");
        rt.eval(&script, "mse_incremental_append.js")
            .expect("append");
        rt.advance(Duration::from_millis(1))
            .expect("advance append");
        rt.run_microtasks().expect("microtasks append");
    }

    let lengths = seen.lock().expect("lock").clone();
    let init_len = rt
        .eval("globalThis.__incInitLen", "mse_incremental_len.js")
        .expect("init length")
        .parse::<usize>()
        .expect("number");
    assert!(
        lengths.len() >= 2,
        "expected at least two media-segment decode calls, got {lengths:?}"
    );
    let seg_len = rt
        .eval("globalThis.__incSeg1.length", "mse_incremental_seg_len.js")
        .expect("segment length")
        .parse::<usize>()
        .expect("number");
    assert_eq!(
        lengths[0],
        init_len + seg_len,
        "first decode must be init + first segment only, got {lengths:?}"
    );
    assert_eq!(
        lengths[1],
        init_len + seg_len,
        "second decode must be init + second segment only, not the whole history: {lengths:?}"
    );
}
