//! TDD tests for the `HTMLMediaElement` clock (WHATWG HTML §4.8.11.8 "playing the media
//! resource"): a redundant `play()` keeps the elapsed time, and seeking to the end leaves
//! `ended` and `paused` consistent.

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
fn second_play_does_not_discard_elapsed_time() {
    let mut rt = seeded(4);
    let _ = rt.run_until(0);
    let base = rt.now_ms();
    rt.eval(
        "
        var v = document.getElementById('v');
        v.play();
        setTimeout(function () { v.play(); }, 500);
        ",
        "media_honesty.js",
    )
    .expect("eval double play");

    let _ = rt.run_until(base + 500);
    let text = rt
        .eval(
            "JSON.stringify({cur: v.currentTime, paused: v.paused});",
            "media_honesty.js",
        )
        .expect("eval current time");
    assert!(
        text.contains(r#""cur":0.5"#),
        "a redundant play() must not rewind the clock: {text}"
    );

    let _ = rt.run_until(base + 1500);
    let text = rt
        .eval("JSON.stringify({cur: v.currentTime});", "media_honesty.js")
        .expect("eval later time");
    assert!(text.contains(r#""cur":1.5"#), "{text}");
}

#[test]
fn seek_to_end_pauses_and_ends_consistently() {
    let mut rt = seeded(4);
    let _ = rt.run_until(0);
    let base = rt.now_ms();
    rt.eval(
        "
        var v = document.getElementById('v');
        v.play();
        ",
        "media_honesty.js",
    )
    .expect("eval play");
    let _ = rt.run_until(base + 500);

    let text = rt
        .eval(
            "
            v.currentTime = v.duration;
            JSON.stringify({ended: v.ended, paused: v.paused, cur: v.currentTime});
            ",
            "media_honesty.js",
        )
        .expect("eval seek to end");
    assert!(text.contains(r#""ended":true"#), "{text}");
    assert!(
        text.contains(r#""paused":true"#),
        "ended playback is paused: {text}"
    );
    assert!(text.contains(r#""cur":4"#), "{text}");
}
