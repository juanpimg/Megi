//! TDD tests for Task 13: explicit EME/DRM degradation (`NotSupportedError` on
//! `requestMediaKeySystemAccess` and refusal of encrypted ISO BMFF init segments).

#![cfg(feature = "js")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use megi_html::parse_document;
use megi_js::DecodedMediaView;
use megi_js::runtime::JsRuntime;

#[test]
fn eme_request_media_key_system_access_rejects_and_encrypted_init_refuses_decode() {
    let mut rt = JsRuntime::new().expect("runtime");
    *rt.document_mut() = parse_document(
        "<!doctype html><html><body><video id='v'></video></body></html>",
        false,
    );
    let decode_calls = Arc::new(AtomicUsize::new(0));
    let decode_cb = Arc::clone(&decode_calls);
    rt.set_media_decode_provider(Arc::new(move |_bytes, _mime| {
        decode_cb.fetch_add(1, Ordering::Relaxed);
        Ok(DecodedMediaView::default())
    }));

    rt.eval(
        r#"
        (function () {
          globalThis.__emeOut = { rejectedName: '', sbEvents: [], errCode: 0 };
          navigator.requestMediaKeySystemAccess('com.widevine.alpha', [
            { initDataTypes: ['cenc'], videoCapabilities: [{ contentType: 'video/mp4; codecs="avc1.42E01E"' }] }
          ]).catch(function (err) {
            globalThis.__emeOut.rejectedName = err && err.name ? err.name : String(err);
          });

          function u32be(n) { return [(n>>>24)&255,(n>>>16)&255,(n>>>8)&255,n&255]; }
          function box(tag, payload) {
            return u32be(8 + payload.length).concat([tag.charCodeAt(0),tag.charCodeAt(1),tag.charCodeAt(2),tag.charCodeAt(3)]).concat(payload);
          }
          var pssh = box('pssh', [0,0,0,0, 1,2,3,4, 5,6,7,8, 9,10,11,12, 13,14,15,16, 0,0,0,0]);
          var moov = box('moov', pssh);
          var encInit = new Uint8Array(box('ftyp', [0x69,0x73,0x6f,0x35]).concat(moov));

          var v = document.getElementById('v');
          var ms = new MediaSource();
          globalThis.__v = v;
          ms.addEventListener('sourceopen', function () {
            var sb = ms.addSourceBuffer('video/mp4; codecs="avc1.42E01E"');
            globalThis.__sb = sb;
            sb.addEventListener('error', function () { globalThis.__emeOut.sbEvents.push('error'); });
            sb.addEventListener('update', function () { globalThis.__emeOut.sbEvents.push('update'); });
            sb.addEventListener('updateend', function () { globalThis.__emeOut.sbEvents.push('updateend'); });
            sb.appendBuffer(encInit);
          });
          v.srcObject = ms;
        })();
        "#,
        "eme_test.js",
    )
    .expect("eval");
    rt.run_microtasks().expect("microtasks");

    let json = rt
        .eval(
            "JSON.stringify({ rejectedName: globalThis.__emeOut.rejectedName, sbEvents: globalThis.__emeOut.sbEvents, errCode: globalThis.__v.error ? globalThis.__v.error.code : 0, bufLen: globalThis.__sb.buffered.length })",
            "eme_check.js",
        )
        .expect("check");

    assert!(
        json.contains("\"rejectedName\":\"NotSupportedError\""),
        "{json}"
    );
    assert!(json.contains("\"error\""), "{json}");
    assert!(json.contains("\"updateend\""), "{json}");
    assert!(!json.contains("\"update\""), "{json}");
    assert!(json.contains("\"errCode\":4"), "{json}");
    assert!(json.contains("\"bufLen\":0"), "{json}");
    assert_eq!(
        decode_calls.load(Ordering::Relaxed),
        0,
        "encrypted segment must never invoke decode provider"
    );
}
