//! TDD tests for the honest `HTMLMediaElement` surface.
//!
//! - WHATWG HTML §4.8.11.7 (seeking): `seeking` is true from the seek request until the
//!   seek completes, and `seeked` fires asynchronously, not inside the same tick.

#![cfg(feature = "js")]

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
