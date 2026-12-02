//! TDD tests for Task 6: W3C MSE §3 `timestampOffset`, `appendWindowStart`/`End`,
//! `remove(start, end)`, `abort()`, and `readyState`/`sourceended` transitions.

#![cfg(feature = "js")]

use std::sync::Arc;

use megi_html::parse_document;
use megi_js::runtime::JsRuntime;
use megi_js::{DecodedMediaView, MediaFrameView};

#[test]
fn mse_timestamp_offset_remove_split_and_append_window_clipping() {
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
            duration_secs: 2.0,
            width: 2,
            height: 2,
            frames: vec![
                MediaFrameView {
                    pts_secs: 0.2,
                    width: 2,
                    height: 2,
                    rgba: [255, 0, 0, 255].repeat(4),
                },
                MediaFrameView {
                    pts_secs: 0.7,
                    width: 2,
                    height: 2,
                    rgba: [0, 255, 0, 255].repeat(4),
                },
                MediaFrameView {
                    pts_secs: 1.3,
                    width: 2,
                    height: 2,
                    rgba: [0, 0, 255, 255].repeat(4),
                },
            ],
            sample_rate: 48_000,
            channels: 1,
            pcm: vec![0.1; 480],
        })
    }));

    rt.eval(
        r#"
        (function () {
          var v = document.getElementById('v');
          var ms = new MediaSource();
          globalThis.__ms = ms;
          ms.addEventListener('sourceopen', function () {
            if (globalThis.__sb) return;
            var sb = ms.addSourceBuffer('video/webm; codecs="vp9"');
            globalThis.__sb = sb;
            sb.timestampOffset = 10;
            sb.appendBuffer(new Uint8Array([0x1A, 0x45, 0xDF, 0xA3, 1, 2]));
          });
          v.srcObject = ms;
        })();
        "#,
        "sem_setup.js",
    )
    .expect("setup");
    rt.run_microtasks().expect("after first append");

    rt.eval("globalThis.__sb.remove(10.5, 11.0);", "sem_remove.js")
        .expect("remove");
    rt.run_microtasks().expect("after remove");

    let split_json = rt
        .eval(
            r#"
            JSON.stringify({
              len: globalThis.__sb.buffered.length,
              s0: globalThis.__sb.buffered.start(0),
              e0: globalThis.__sb.buffered.end(0),
              s1: globalThis.__sb.buffered.start(1),
              e1: globalThis.__sb.buffered.end(1),
              dur: globalThis.__ms.duration,
            })
            "#,
            "sem_split.js",
        )
        .expect("split check");
    assert!(split_json.contains("\"len\":2"), "{split_json}");
    assert!(split_json.contains("\"s0\":10"), "{split_json}");
    assert!(split_json.contains("\"e0\":10.5"), "{split_json}");
    assert!(split_json.contains("\"s1\":11"), "{split_json}");
    assert!(split_json.contains("\"e1\":12"), "{split_json}");

    // Frame at pts 10.7 must have been removed from the MSE store, leaving 10.2 and 11.3.
    let store = rt.mse_media();
    let entry = store
        .entries()
        .find(|(id, _)| *id == node)
        .expect("stored")
        .1;
    assert_eq!(
        entry.frames.len(),
        2,
        "middle frame in [10.5, 11) must be removed"
    );
    assert!((entry.frames[0].pts_secs - 10.2).abs() < 1e-6);
    assert!((entry.frames[1].pts_secs - 11.3).abs() < 1e-6);

    // Windowed append: timestampOffset = 20 clamped to [20.5, 21.5].
    rt.eval(
        r#"
        globalThis.__sb.timestampOffset = 20;
        globalThis.__sb.appendWindowStart = 20.5;
        globalThis.__sb.appendWindowEnd = 21.5;
        globalThis.__sb.appendBuffer(new Uint8Array([0x1A, 0x45, 0xDF, 0xA3, 3, 4]));
        "#,
        "sem_window.js",
    )
    .expect("window append");
    rt.run_microtasks().expect("after window append");

    let win_json = rt
        .eval(
            "JSON.stringify({ len: globalThis.__sb.buffered.length, s2: globalThis.__sb.buffered.start(2), e2: globalThis.__sb.buffered.end(2) })",
            "sem_win_check.js",
        )
        .expect("win check");
    assert!(win_json.contains("\"len\":3"), "{win_json}");
    assert!(win_json.contains("\"s2\":20.5"), "{win_json}");
    assert!(win_json.contains("\"e2\":21.5"), "{win_json}");
}

#[test]
fn mse_abort_cancels_updating_append_and_reopens_after_end_of_stream() {
    let mut rt = JsRuntime::new().expect("runtime");
    *rt.document_mut() = parse_document(
        "<!doctype html><html><body><video id='v'></video></body></html>",
        false,
    );
    rt.set_media_decode_provider(Arc::new(|_bytes, _mime| {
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
            sample_rate: 0,
            channels: 0,
            pcm: Vec::new(),
        })
    }));

    rt.eval(
        r#"
        (function () {
          globalThis.__abortEvents = [];
          var ms = new MediaSource();
          globalThis.__ms = ms;
          ms.addEventListener('sourceopen', function () {
            globalThis.__abortEvents.push('sourceopen:' + ms.readyState);
            if (!globalThis.__sb) {
              var sb = ms.addSourceBuffer('video/webm; codecs="vp9"');
              globalThis.__sb = sb;
              sb.addEventListener('abort', function () { globalThis.__abortEvents.push('abort'); });
              sb.addEventListener('update', function () { globalThis.__abortEvents.push('update'); });
              sb.addEventListener('updateend', function () { globalThis.__abortEvents.push('updateend'); });
              sb.appendBuffer(new Uint8Array([0x1A, 0x45, 0xDF, 0xA3, 1]));
              sb.abort();
            }
          });
          ms.addEventListener('sourceended', function () {
            globalThis.__abortEvents.push('sourceended');
          });
          document.getElementById('v').srcObject = ms;
        })();
        "#,
        "sem_abort.js",
    )
    .expect("abort setup");
    rt.run_microtasks().expect("after abort microtasks");

    let abort_json = rt
        .eval(
            "JSON.stringify({ updating: globalThis.__sb.updating, bufLen: globalThis.__sb.buffered.length, events: globalThis.__abortEvents })",
            "sem_abort_check.js",
        )
        .expect("abort check");
    assert!(abort_json.contains("\"updating\":false"), "{abort_json}");
    assert!(abort_json.contains("\"bufLen\":0"), "{abort_json}");
    assert!(
        abort_json.contains("\"abort\",\"updateend\""),
        "{abort_json}"
    );
    assert!(
        !abort_json.contains("\"update\""),
        "aborted append must never commit `update`: {abort_json}"
    );

    // endOfStream -> sourceended, then another append reopens -> sourceopen.
    rt.eval(
        r#"
        globalThis.__ms.endOfStream();
        globalThis.__endedState = globalThis.__ms.readyState;
        "#,
        "sem_end.js",
    )
    .expect("end");
    rt.run_microtasks().expect("after end");
    let ended = rt
        .eval("globalThis.__endedState", "check_ended.js")
        .expect("ended");
    assert_eq!(ended, "ended");

    rt.eval(
        "globalThis.__sb.appendBuffer(new Uint8Array([0x1A, 0x45, 0xDF, 0xA3, 2]));",
        "sem_reopen.js",
    )
    .expect("reopen");
    rt.run_microtasks().expect("after reopen");
    let reopen = rt
        .eval(
            "JSON.stringify({ ready: globalThis.__ms.readyState, events: globalThis.__abortEvents })",
            "check_reopen.js",
        )
        .expect("reopen check");
    assert!(reopen.contains("\"ready\":\"open\""), "{reopen}");
    assert!(reopen.contains("\"sourceended\""), "{reopen}");
}
