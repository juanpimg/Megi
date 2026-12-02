//! TDD tests for YT-2: Media Source Extensions (`MediaSource`, `SourceBuffer`,
//! `SourceBufferList`, `URL.createObjectURL` binding), `AbortController`/`AbortSignal`,
//! and `ReadableStream` (`start`/`pull`/`cancel` + `tee()`).

#![cfg(feature = "js")]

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
