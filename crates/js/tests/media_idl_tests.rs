//! TDD tests for the honest `HTMLMediaElement` surface.
//!
//! - WebIDL §3.7.5: every interface prototype object carries `@@toStringTag` with the
//!   interface identifier, so `Object.prototype.toString.call(video)` is
//!   `"[object HTMLVideoElement]"` instead of `"[object Object]"`.
//! - WHATWG HTML §4.8.11: `buffered` reports the ranges the user agent *has* buffered,
//!   never the whole duration of a resource it has not decoded.
//! - WHATWG HTML §4.8.11.7 (seeking): `seeking` is true from the seek request until the
//!   seek completes, and `seeked` fires asynchronously, not inside the same tick.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_html::parse_document;
use megi_js::runtime::{JsRuntime, MediaMetadata};

fn metadata(ready_state: u16) -> MediaMetadata {
    MediaMetadata {
        current_src: "https://example.test/clip.webm".to_owned(),
        duration: 4.0,
        video_width: 160,
        video_height: 90,
        ready_state,
        has_audio: false,
        has_video: true,
    }
}

fn seeded(ready_state: u16) -> JsRuntime {
    let mut rt = JsRuntime::new().expect("runtime");
    let doc = parse_document(
        "<!doctype html><html><body>\
         <video id='v' src='clip.webm'><source src='clip.webm' type='video/webm'></video>\
         <audio id='a'></audio>\
         </body></html>",
        false,
    );
    let vid = doc
        .get_elements_by_tag_name("video")
        .into_iter()
        .next()
        .expect("video node");
    *rt.document_mut() = doc;
    rt.seed_media_metadata(vid, metadata(ready_state));
    rt
}

#[test]
fn media_interfaces_expose_webidl_to_string_tag() {
    let mut rt = seeded(4);
    let text = rt
        .eval(
            "
            var v = document.getElementById('v');
            var a = document.getElementById('a');
            var s = v.querySelector('source');
            var tag = Object.getOwnPropertyDescriptor(HTMLVideoElement.prototype, Symbol.toStringTag);
            JSON.stringify({
                video: Object.prototype.toString.call(v),
                audio: Object.prototype.toString.call(a),
                source: Object.prototype.toString.call(s),
                mediaProto: Object.prototype.toString.call(HTMLMediaElement.prototype),
                videoProto: Object.prototype.toString.call(HTMLVideoElement.prototype),
                error: Object.prototype.toString.call(new MediaError(1, 'x')),
                ranges: Object.prototype.toString.call(v.buffered),
                tag: tag && tag.value,
                enumerable: tag && tag.enumerable,
                writable: tag && tag.writable,
            });
            ",
            "media_honesty.js",
        )
        .expect("eval toStringTag");

    assert!(
        text.contains(r#""video":"[object HTMLVideoElement]""#),
        "{text}"
    );
    assert!(
        text.contains(r#""audio":"[object HTMLAudioElement]""#),
        "{text}"
    );
    assert!(
        text.contains(r#""source":"[object HTMLSourceElement]""#),
        "{text}"
    );
    assert!(
        text.contains(r#""mediaProto":"[object HTMLMediaElement]""#),
        "{text}"
    );
    assert!(
        text.contains(r#""videoProto":"[object HTMLVideoElement]""#),
        "{text}"
    );
    assert!(text.contains(r#""error":"[object MediaError]""#), "{text}");
    assert!(text.contains(r#""ranges":"[object TimeRanges]""#), "{text}");
    assert!(text.contains(r#""tag":"HTMLVideoElement""#), "{text}");
    assert!(text.contains(r#""enumerable":false"#), "{text}");
    assert!(text.contains(r#""writable":false"#), "{text}");
}

#[test]
fn buffered_does_not_claim_undecoded_data() {
    // HAVE_METADATA: the container header was parsed, nothing has been decoded yet.
    let mut rt = seeded(1);
    let text = rt
        .eval(
            "
            var v = document.getElementById('v');
            JSON.stringify({
                ready: v.readyState,
                buffered: v.buffered.length,
                seekable: v.seekable.length,
                seekableEnd: v.seekable.length ? v.seekable.end(0) : -1,
                duration: v.duration,
            });
            ",
            "media_honesty.js",
        )
        .expect("eval buffered");
    assert!(text.contains(r#""ready":1"#), "{text}");
    assert!(text.contains(r#""buffered":0"#), "{text}");
    assert!(text.contains(r#""seekable":1"#), "{text}");
    assert!(text.contains(r#""seekableEnd":4"#), "{text}");

    // HAVE_ENOUGH_DATA: the frames are decoded, so the buffered range is real.
    let mut rt = seeded(4);
    let text = rt
        .eval(
            "
            var v = document.getElementById('v');
            JSON.stringify({
                buffered: v.buffered.length,
                end: v.buffered.length ? v.buffered.end(0) : -1,
            });
            ",
            "media_honesty.js",
        )
        .expect("eval buffered ready");
    assert!(text.contains(r#""buffered":1"#), "{text}");
    assert!(text.contains(r#""end":4"#), "{text}");
}

#[test]
fn seek_events_are_asynchronous_and_seeking_is_observable() {
    let mut rt = seeded(4);
    let _ = rt.run_until(0);
    rt.eval(
        "
        globalThis.__log = [];
        var v = document.getElementById('v');
        ['seeking', 'seeked', 'timeupdate'].forEach(function (ev) {
            v.addEventListener(ev, function () { __log.push(ev); });
        });
        v.currentTime = 2.5;
        globalThis.__seekingNow = v.seeking;
        globalThis.__logNow = __log.slice();
        ",
        "media_honesty.js",
    )
    .expect("eval seek");

    let immediate = rt
        .eval(
            "JSON.stringify({seeking: __seekingNow, log: __logNow, cur: v.currentTime});",
            "media_honesty.js",
        )
        .expect("eval immediate");
    assert!(
        immediate.contains(r#""seeking":true"#),
        "seeking must be observable until the seek completes: {immediate}"
    );
    assert!(
        immediate.contains(r#""log":["seeking"]"#),
        "only `seeking` fires synchronously: {immediate}"
    );
    assert!(immediate.contains(r#""cur":2.5"#), "{immediate}");

    rt.run_microtasks().expect("microtasks");
    let after = rt
        .eval(
            "JSON.stringify({seeking: v.seeking, log: __log});",
            "media_honesty.js",
        )
        .expect("eval after microtasks");
    assert!(after.contains(r#""seeking":false"#), "{after}");
    assert!(
        after.contains(r#""log":["seeking","timeupdate","seeked"]"#),
        "timeupdate and seeked are queued, in that order: {after}"
    );
}
