//! TDD tests for YT-2: Media Source Extensions (`MediaSource`, `SourceBuffer`,
//! `SourceBufferList`, `URL.createObjectURL` binding), `AbortController`/`AbortSignal`,
//! and `ReadableStream` (`start`/`pull`/`cancel` + `tee()`).

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_html::parse_document;
use megi_js::runtime::JsRuntime;

#[test]
fn media_source_and_source_buffer_lifecycle_via_object_url() {
    megi_js::set_external_media_codecs(true);
    let mut rt = JsRuntime::new().expect("runtime");
    let doc = parse_document(
        "<!doctype html><html><body><video id='v'></video></body></html>",
        false,
    );
    *rt.document_mut() = doc;

    let setup = rt
        .eval(
            r#"
            (function () {
              function u32be(n) {
                return [(n >>> 24) & 255, (n >>> 16) & 255, (n >>> 8) & 255, n & 255];
              }
              function box(tag, payload) {
                var total = 8 + payload.length;
                var out = u32be(total).concat([
                  tag.charCodeAt(0), tag.charCodeAt(1), tag.charCodeAt(2), tag.charCodeAt(3)
                ]);
                return out.concat(payload);
              }
              function fullbox(tag, version, flags, payload) {
                var vf = [version & 255, (flags >>> 16) & 255, (flags >>> 8) & 255, flags & 255];
                return box(tag, vf.concat(payload));
              }
              var ftyp = box('ftyp', [0x69, 0x73, 0x6f, 0x35, 0, 0, 0, 0, 0x69, 0x73, 0x6f, 0x35]);
              var mvhd = fullbox('mvhd', 0, 0, [0,0,0,0, 0,0,0,0].concat(u32be(1000)).concat(u32be(4000)));
              var mdhd = fullbox('mdhd', 0, 0, [0,0,0,0, 0,0,0,0].concat(u32be(1000)).concat(u32be(4000)));
              var mdia = box('mdia', mdhd);
              var trak = box('trak', mdia);
              var moov = box('moov', mvhd.concat(trak));
              globalThis.__ytInitSeg = new Uint8Array(ftyp.concat(moov));

              var tfhd = fullbox('tfhd', 0, 0x020000, u32be(1));
              var tfdt = fullbox('tfdt', 0, 0, u32be(0));
              var trun = fullbox('trun', 0, 0x000100, u32be(1).concat(u32be(2000)));
              var traf = box('traf', tfhd.concat(tfdt).concat(trun));
              var moof = box('moof', traf);
              var mdat = box('mdat', [1, 2, 3, 4]);
              globalThis.__ytMediaSeg = new Uint8Array(moof.concat(mdat));

              var events = [];
              var v = document.getElementById('v');
              var ms = new MediaSource();
              globalThis.__ytMs = ms;
              globalThis.__ytEvents = events;
              globalThis.__ytVideo = v;
              globalThis.__ytBeforeOpen = ms.readyState;
              globalThis.__ytUrl = URL.createObjectURL(ms);

              ms.addEventListener('sourceopen', function () {
                events.push('sourceopen:' + ms.readyState);
                var sb = ms.addSourceBuffer('video/mp4; codecs="avc1.42E01E"');
                globalThis.__ytSb = sb;
                sb.addEventListener('updatestart', function () { events.push('updatestart'); });
                sb.addEventListener('update', function () { events.push('update'); });
                sb.addEventListener('updateend', function () {
                  events.push('updateend');
                  if (events.filter(function (e) { return e === 'updateend'; }).length === 2) {
                    ms.endOfStream();
                  }
                });
                sb.appendBuffer(globalThis.__ytInitSeg);
                events.push('updating_after_init:' + sb.updating);
              });
              ms.addEventListener('sourceended', function () {
                events.push('sourceended:' + ms.readyState);
              });

              v.src = globalThis.__ytUrl;
              return 'armed';
            })();
            "#,
            "mse_setup.js",
        )
        .expect("setup eval");
    assert_eq!(setup, "armed");
    rt.run_microtasks().expect("microtasks after sourceopen");

    rt.eval(
        r#"
        Promise.resolve().then(function () {
          if (globalThis.__ytSb && !globalThis.__ytSb.updating) {
            globalThis.__ytSb.appendBuffer(globalThis.__ytMediaSeg);
          }
        });
        "#,
        "mse_append2.js",
    )
    .expect("schedule second append");

    rt.run_microtasks().expect("microtasks after append");

    let result = rt
        .eval(
            r#"
            JSON.stringify({
              supportedMp4: MediaSource.isTypeSupported('video/mp4; codecs="avc1.42E01E"'),
              supportedVp9Opus: MediaSource.isTypeSupported('video/webm; codecs="vp9, opus"'),
              unsupportedGarbage: MediaSource.isTypeSupported('application/octet-stream'),
              beforeOpen: globalThis.__ytBeforeOpen,
              isBlobUrl: globalThis.__ytUrl.indexOf('blob:') === 0,
              sbCount: globalThis.__ytMs.sourceBuffers.length,
              activeCount: globalThis.__ytMs.activeSourceBuffers.length,
              finalState: globalThis.__ytMs.readyState,
              duration: globalThis.__ytMs.duration,
              bufferedLen: globalThis.__ytSb ? globalThis.__ytSb.buffered.length : -1,
              bufStart: globalThis.__ytSb && globalThis.__ytSb.buffered.length > 0 ? globalThis.__ytSb.buffered.start(0) : -1,
              bufEnd: globalThis.__ytSb && globalThis.__ytSb.buffered.length > 0 ? globalThis.__ytSb.buffered.end(0) : -1,
              videoBufferedLen: globalThis.__ytVideo.buffered.length,
              events: globalThis.__ytEvents,
            });
            "#,
            "mse_check.js",
        )
        .expect("result eval");
    assert!(result.contains("\"supportedMp4\":true"), "{result}");
    assert!(result.contains("\"supportedVp9Opus\":true"), "{result}");
    assert!(result.contains("\"unsupportedGarbage\":false"), "{result}");
    assert!(result.contains("\"beforeOpen\":\"closed\""), "{result}");
    assert!(result.contains("\"isBlobUrl\":true"), "{result}");
    assert!(result.contains("\"sbCount\":1"), "{result}");
    assert!(result.contains("\"activeCount\":1"), "{result}");
    assert!(result.contains("\"finalState\":\"ended\""), "{result}");
    assert!(result.contains("\"bufferedLen\":1"), "{result}");
    assert!(result.contains("\"bufStart\":0"), "{result}");
    assert!(result.contains("\"bufEnd\":2"), "{result}");
    assert!(result.contains("\"videoBufferedLen\":1"), "{result}");
}

#[test]
fn abort_signal_combinators_and_readable_stream_underlying_source() {
    let mut rt = JsRuntime::new().expect("runtime");
    let out = rt
        .eval(
            r#"
            (function () {
              var preAborted = AbortSignal.abort('stopped');
              var c1 = new AbortController();
              var c2 = new AbortController();
              var combined = AbortSignal.any([c1.signal, c2.signal]);
              var combinedFired = false;
              combined.addEventListener('abort', function () { combinedFired = true; });
              c2.abort('cancelled-by-c2');

              var stream = new ReadableStream({
                start: function (controller) {
                  controller.enqueue(new Uint8Array([10, 20]));
                  controller.enqueue(new Uint8Array([30, 40]));
                  controller.close();
                }
              });
              var branches = stream.tee();
              globalThis.__rsOut = {};
              var r1 = branches[0].getReader();
              var r2 = branches[1].getReader();
              Promise.all([r1.read(), r1.read(), r1.read(), r2.read()]).then(function (res) {
                globalThis.__rsOut = {
                  preAborted: preAborted.aborted,
                  preReason: preAborted.reason,
                  combinedAborted: combined.aborted,
                  combinedReason: combined.reason,
                  combinedFired: combinedFired,
                  r1First: Array.from(res[0].value),
                  r1Second: Array.from(res[1].value),
                  r1Done: res[2].done,
                  r2First: Array.from(res[3].value),
                  respHasStream: (new Response({ status: 200, bodyBytes: [1, 2, 3, 4] })).body instanceof ReadableStream,
                };
              });
              return 'pending';
            })();
            "#,
            "stream_test.js",
        )
        .expect("eval");
    assert_eq!(out, "pending");
    rt.run_microtasks().expect("microtasks for stream");
    let json = rt
        .eval("JSON.stringify(globalThis.__rsOut);", "stream_read.js")
        .expect("read out");
    assert!(json.contains("\"preAborted\":true"), "{json}");
    assert!(json.contains("\"preReason\":\"stopped\""), "{json}");
    assert!(json.contains("\"combinedAborted\":true"), "{json}");
    assert!(
        json.contains("\"combinedReason\":\"cancelled-by-c2\""),
        "{json}"
    );
    assert!(json.contains("\"combinedFired\":true"), "{json}");
    assert!(json.contains("\"r1First\":[10,20]"), "{json}");
    assert!(json.contains("\"r1Second\":[30,40]"), "{json}");
    assert!(json.contains("\"r1Done\":true"), "{json}");
    assert!(json.contains("\"r2First\":[10,20]"), "{json}");
    assert!(json.contains("\"respHasStream\":true"), "{json}");
}

#[test]
fn source_buffer_accumulates_and_decodes_via_provider() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use megi_js::{DecodedMediaView, MediaFrameView};

    let seen_len = Arc::new(AtomicUsize::new(0));
    let seen_len_cb = Arc::clone(&seen_len);

    let mut rt = JsRuntime::new().expect("runtime");
    *rt.document_mut() = parse_document(
        "<!doctype html><html><body><video id='v'></video></body></html>",
        false,
    );
    rt.set_media_decode_provider(Arc::new(move |bytes, _mime| {
        seen_len_cb.store(bytes.len(), Ordering::Relaxed);
        Ok(DecodedMediaView {
            duration_secs: 1.25,
            width: 4,
            height: 2,
            frames: vec![
                MediaFrameView {
                    pts_secs: 0.0,
                    width: 4,
                    height: 2,
                    rgba: vec![255; 4 * 2 * 4],
                },
                MediaFrameView {
                    pts_secs: 0.5,
                    width: 4,
                    height: 2,
                    rgba: vec![128; 4 * 2 * 4],
                },
            ],
            sample_rate: 48_000,
            channels: 2,
            pcm: vec![0.5, -0.5, 0.25, -0.25],
        })
    }));

    rt.eval(
        r#"
        (function () {
          function u32be(n) { return [(n>>>24)&255,(n>>>16)&255,(n>>>8)&255,n&255]; }
          function box(tag, payload) {
            return u32be(8 + payload.length).concat([tag.charCodeAt(0),tag.charCodeAt(1),tag.charCodeAt(2),tag.charCodeAt(3)]).concat(payload);
          }
          function fullbox(tag, v, f, payload) {
            return box(tag, [v&255,(f>>>16)&255,(f>>>8)&255,f&255].concat(payload));
          }
          var mdhd = fullbox('mdhd', 0, 0, [0,0,0,0,0,0,0,0].concat(u32be(1000)).concat(u32be(1250)));
          globalThis.__initSeg = new Uint8Array(box('ftyp', [0x69,0x73,0x6f,0x35]).concat(box('moov', box('trak', box('mdia', mdhd)))));
          var tfdt = fullbox('tfdt', 0, 0, u32be(0));
          var trun = fullbox('trun', 0, 0x000100, u32be(1).concat(u32be(1250)));
          globalThis.__mediaSeg = new Uint8Array(box('moof', box('traf', tfdt.concat(trun))).concat(box('mdat', [9,8,7,6])));

          globalThis.__events = [];
          var ms = new MediaSource();
          globalThis.__ms = ms;
          ms.addEventListener('sourceopen', function () {
            var sb = ms.addSourceBuffer('video/mp4; codecs="avc1.42E01E"');
            globalThis.__sb = sb;
            sb.addEventListener('updatestart', function () { globalThis.__events.push('updatestart'); });
            sb.addEventListener('update', function () { globalThis.__events.push('update'); });
            sb.addEventListener('updateend', function () { globalThis.__events.push('updateend'); });
            sb.addEventListener('error', function () { globalThis.__events.push('error'); });
            sb.appendBuffer(globalThis.__initSeg);
          });
          document.getElementById('v').srcObject = ms;
        })();
        "#,
        "decode_setup.js",
    )
    .expect("setup");
    rt.run_microtasks().expect("after init");

    rt.eval(
        "globalThis.__sb.appendBuffer(globalThis.__mediaSeg);",
        "decode_media.js",
    )
    .expect("media append");
    rt.run_microtasks().expect("after media");

    let out = rt
        .eval(
            r#"
            JSON.stringify({
              sameLen: Boolean(globalThis.__sb._appended && globalThis.__sb._appended.byteLength === globalThis.__initSeg.byteLength + globalThis.__mediaSeg.byteLength),
              frameCount: globalThis.__sb._decoded ? globalThis.__sb._decoded.frames.length : -1,
              width: globalThis.__sb._decoded ? globalThis.__sb._decoded.width : -1,
              bufEnd: globalThis.__sb.buffered.length > 0 ? globalThis.__sb.buffered.end(0) : -1,
              events: globalThis.__events,
            });
            "#,
            "decode_verify.js",
        )
        .expect("verify");

    assert!(out.contains("\"sameLen\":true"), "{out}");
    assert!(out.contains("\"frameCount\":2"), "{out}");
    assert!(out.contains("\"width\":4"), "{out}");
    assert!(out.contains("\"bufEnd\":1.25"), "{out}");
    assert!(
        seen_len.load(Ordering::Relaxed) > 20,
        "provider must receive accumulated init+media bytes"
    );
}

#[test]
fn source_buffer_fires_error_event_when_decode_fails() {
    use std::sync::Arc;

    let mut rt = JsRuntime::new().expect("runtime");
    *rt.document_mut() = parse_document(
        "<!doctype html><html><body><video id='v'></video></body></html>",
        false,
    );
    rt.set_media_decode_provider(Arc::new(|_bytes, _mime| Err("corrupt segment".to_owned())));

    rt.eval(
        r#"
        (function () {
          globalThis.__errEvents = [];
          var ms = new MediaSource();
          ms.addEventListener('sourceopen', function () {
            var sb = ms.addSourceBuffer('video/webm; codecs="vp9, opus"');
            globalThis.__sbErr = sb;
            sb.addEventListener('updatestart', function () { globalThis.__errEvents.push('updatestart'); });
            sb.addEventListener('update', function () { globalThis.__errEvents.push('update'); });
            sb.addEventListener('error', function () { globalThis.__errEvents.push('error'); });
            sb.addEventListener('updateend', function () { globalThis.__errEvents.push('updateend'); });
            sb.appendBuffer(new Uint8Array([0x1A, 0x45, 0xDF, 0xA3, 1, 2]));
          });
          document.getElementById('v').srcObject = ms;
        })();
        "#,
        "decode_err.js",
    )
    .expect("eval");
    rt.run_microtasks().expect("microtasks");

    let out = rt
        .eval(
            "JSON.stringify({ updating: globalThis.__sbErr.updating, bufLen: globalThis.__sbErr.buffered.length, events: globalThis.__errEvents })",
            "err_check.js",
        )
        .expect("check");
    assert!(out.contains("\"updating\":false"), "{out}");
    assert!(out.contains("\"bufLen\":0"), "{out}");
    assert!(out.contains("\"error\""), "{out}");
    assert!(out.contains("\"updateend\""), "{out}");
    assert!(!out.contains("\"update\""), "{out}");
}

#[test]
fn init_only_segments_with_zero_duration_wait_for_media_chunks() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    megi_js::set_external_media_codecs(true);
    let mut rt = JsRuntime::new().expect("runtime");
    *rt.document_mut() = parse_document(
        "<!doctype html><html><body><video id='v'></video></body></html>",
        false,
    );
    let decode_calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&decode_calls);
    rt.set_media_decode_provider(Arc::new(move |_bytes, _mime| {
        seen.fetch_add(1, Ordering::Relaxed);
        Ok(megi_js::DecodedMediaView {
            duration_secs: 1.0,
            sample_rate: 48_000,
            channels: 2,
            pcm: vec![0.1; 1024],
            ..Default::default()
        })
    }));

    rt.eval(
        r#"
        (function () {
          function u32be(n) { return [(n>>>24)&255,(n>>>16)&255,(n>>>8)&255,n&255]; }
          function box(tag, payload) {
            return u32be(8 + payload.length).concat([tag.charCodeAt(0),tag.charCodeAt(1),tag.charCodeAt(2),tag.charCodeAt(3)], payload);
          }
          function fullbox(tag, v, f, payload) {
            return box(tag, [v, (f>>>16)&255, (f>>>8)&255, f&255].concat(payload));
          }
          // fMP4 init segment with mvhd duration = 0 (common in live/YouTube DASH).
          var ftyp = box('ftyp', [0x69,0x73,0x6f,0x35,0,0,0,0,0x69,0x73,0x6f,0x35]);
          var mvhd = fullbox('mvhd', 0, 0, [0,0,0,0, 0,0,0,0].concat(u32be(1000)).concat(u32be(0)));
          var moov = box('moov', mvhd);
          var mp4Init = new Uint8Array(ftyp.concat(moov));
          // WebM init segment: EBML header + Tracks ID (0x1654AE6B), no Cluster.
          var webmInit = new Uint8Array([0x1A,0x45,0xDF,0xA3, 0x01,0x00, 0x16,0x54,0xAE,0x6B, 0x80]);
          globalThis.__initOk = false;
          var ms = new MediaSource();
          ms.addEventListener('sourceopen', function () {
            var sbA = ms.addSourceBuffer('audio/mp4; codecs="mp4a.40.2"');
            var sbB = ms.addSourceBuffer('audio/webm; codecs="opus"');
            sbA.addEventListener('update', function () {
              sbB.appendBuffer(webmInit);
            });
            sbB.addEventListener('update', function () {
              globalThis.__initOk = true;
            });
            sbA.appendBuffer(mp4Init);
          });
          document.getElementById('v').srcObject = ms;
        })();
        "#,
        "init_only.js",
    )
    .expect("eval");
    rt.run_microtasks().expect("microtasks");
    assert_eq!(
        rt.eval("Boolean(globalThis.__initOk)", "ok.js").unwrap(),
        "true"
    );
    assert_eq!(
        decode_calls.load(Ordering::Relaxed),
        0,
        "init-only fMP4 (duration=0) and WebM (Tracks without Cluster) must not trigger decode"
    );
}

#[test]
fn mse_video_fires_readiness_and_playing_events() {
    megi_js::set_external_media_codecs(true);
    let mut rt = JsRuntime::new().expect("runtime");
    *rt.document_mut() = parse_document(
        "<!doctype html><html><body><video id='v'></video></body></html>",
        false,
    );
    rt.eval(
        r#"
        (function () {
          function u32be(n) { return [(n>>>24)&255,(n>>>16)&255,(n>>>8)&255,n&255]; }
          function box(tag, payload) {
            return u32be(8 + payload.length).concat([tag.charCodeAt(0),tag.charCodeAt(1),tag.charCodeAt(2),tag.charCodeAt(3)], payload);
          }
          function fullbox(tag, v, f, payload) {
            return box(tag, [v, (f>>>16)&255, (f>>>8)&255, f&255].concat(payload));
          }
          var ftyp = box('ftyp', [0x69,0x73,0x6f,0x35,0,0,0,0,0x69,0x73,0x6f,0x35]);
          var mvhd = fullbox('mvhd', 0, 0, [0,0,0,0, 0,0,0,0].concat(u32be(1000)).concat(u32be(4000)));
          var initSeg = new Uint8Array(ftyp.concat(box('moov', mvhd)));
          var tfdt = fullbox('tfdt', 0, 0, u32be(0));
          var trun = fullbox('trun', 0, 0x000100, u32be(1).concat(u32be(2000)));
          var mediaSeg = new Uint8Array(box('moof', box('traf', tfdt.concat(trun))).concat(box('mdat', [1,2,3,4])));

          var v = document.getElementById('v');
          globalThis.__mseEvs = [];
          ['loadedmetadata', 'durationchange', 'loadeddata', 'canplay', 'canplaythrough', 'play', 'playing'].forEach(function (ev) {
            v.addEventListener(ev, function () { globalThis.__mseEvs.push(ev); });
          });
          var ms = new MediaSource();
          ms.addEventListener('sourceopen', function () {
            var sb = ms.addSourceBuffer('video/mp4; codecs="avc1.42E01E"');
            sb.addEventListener('update', function () {
              if (!globalThis.__sentMedia) {
                globalThis.__sentMedia = true;
                sb.appendBuffer(mediaSeg);
              }
            });
            sb.appendBuffer(initSeg);
          });
          v.src = URL.createObjectURL(ms);
          v.play();
        })();
        "#,
        "mse_events.js",
    )
    .expect("eval");
    rt.run_microtasks().expect("microtasks");
    let out = rt
        .eval("JSON.stringify(globalThis.__mseEvs)", "read_evs.js")
        .expect("read");
    assert!(out.contains("\"loadedmetadata\""), "{out}");
    assert!(out.contains("\"loadeddata\""), "{out}");
    assert!(out.contains("\"canplay\""), "{out}");
    assert!(out.contains("\"canplaythrough\""), "{out}");
    assert!(out.contains("\"play\""), "{out}");
    assert!(out.contains("\"playing\""), "{out}");
}
