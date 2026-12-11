//! TDD tests for M6#6 `HTMLMediaElement`, `HTMLVideoElement`, `HTMLAudioElement`,
//! `Audio()`, `HTMLSourceElement`, `TimeRanges`, `canPlayType`, seeking, and virtual clock.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_html::parse_document;
use megi_js::runtime::{JsRuntime, MediaMetadata};

#[test]
fn html_media_element_prototypes_and_can_play_type() {
    let mut rt = JsRuntime::new().expect("runtime");
    let doc = parse_document(
        "<!doctype html><html><body>\
         <video id='v'></video><audio id='a'></audio>\
         </body></html>",
        false,
    );
    *rt.document_mut() = doc;

    let text = rt
        .eval(
            "
            var v = document.getElementById('v');
            var a = document.getElementById('a');
            var ctorAudio = new Audio('clip.wav');
            JSON.stringify({
                vVideo: v instanceof HTMLVideoElement,
                vMedia: v instanceof HTMLMediaElement,
                aAudio: a instanceof HTMLAudioElement,
                aMedia: a instanceof HTMLMediaElement,
                ctorTag: ctorAudio.tagName,
                ctorSrc: ctorAudio.getAttribute('src'),
                haveEnough: HTMLMediaElement.HAVE_ENOUGH_DATA,
                errDecode: MediaError.MEDIA_ERR_DECODE,
                vp8: v.canPlayType('video/webm; codecs=\"vp8\"'),
                wav: a.canPlayType('audio/wav'),
                webmMaybe: v.canPlayType('video/webm'),
                mp4No: v.canPlayType('video/mp4; codecs=\"avc1.42E01E\"'),
            });
            ",
            "media_tests.js",
        )
        .expect("eval prototypes");
    assert!(text.contains("\"vVideo\":true"), "{text}");
    assert!(text.contains("\"vMedia\":true"), "{text}");
    assert!(text.contains("\"aAudio\":true"), "{text}");
    assert!(text.contains("\"aMedia\":true"), "{text}");
    assert!(text.contains("\"ctorTag\":\"AUDIO\""), "{text}");
    assert!(text.contains("\"ctorSrc\":\"clip.wav\""), "{text}");
    assert!(text.contains("\"haveEnough\":4"), "{text}");
    assert!(text.contains("\"errDecode\":3"), "{text}");
    assert!(text.contains("\"vp8\":\"probably\""), "{text}");
    assert!(text.contains("\"wav\":\"probably\""), "{text}");
    assert!(text.contains("\"webmMaybe\":\"maybe\""), "{text}");
    assert!(text.contains("\"mp4No\":\"\""), "{text}");
}

#[test]
fn media_playback_seeking_events_and_virtual_clock() {
    let mut rt = JsRuntime::new().expect("runtime");
    let doc = parse_document(
        "<!doctype html><html><body>\
         <video id='v' src='clip.webm' width='160' height='90'></video>\
         </body></html>",
        false,
    );
    let vid = doc
        .get_elements_by_tag_name("video")
        .into_iter()
        .next()
        .expect("video node");
    *rt.document_mut() = doc;

    rt.seed_media_metadata(
        vid,
        MediaMetadata {
            current_src: "https://example.test/clip.webm".to_owned(),
            duration: 4.0,
            video_width: 160,
            video_height: 90,
            ready_state: 4,
            has_audio: false,
            has_video: true,
        },
    );
    let _ = rt.run_until(0);
    let base = rt.now_ms();

    let _ = rt
        .eval(
            "
        globalThis.__log = [];
        var v = document.getElementById('v');
        ['play', 'playing', 'pause', 'timeupdate', 'seeking', 'seeked', 'ended'].forEach(function (ev) {
            v.addEventListener(ev, function () { __log.push(ev); });
        });
        v.volume = 0.5;
        var p = v.play();
        globalThis.__playOk = false;
        p.then(function () { globalThis.__playOk = true; });
        ",
            "media_tests.js",
        )
        .expect("setup playback");
    rt.run_microtasks().expect("microtasks");
    let _ = rt.run_until(base + 1500);

    let mid_s = rt
        .eval(
            "
            var v = document.getElementById('v');
            var b = v.buffered;
            JSON.stringify({
                playOk: __playOk,
                paused: v.paused,
                cur: v.currentTime,
                dur: v.duration,
                w: v.videoWidth,
                h: v.videoHeight,
                rs: v.readyState,
                bufLen: b.length,
                bufStart: b.start(0),
                bufEnd: b.end(0),
                vol: v.volume,
                log: __log,
            });
            ",
            "media_tests.js",
        )
        .expect("mid state");
    assert!(mid_s.contains("\"playOk\":true"), "{mid_s}");
    assert!(mid_s.contains("\"paused\":false"), "{mid_s}");
    assert!(mid_s.contains("\"cur\":1.5"), "{mid_s}");
    assert!(mid_s.contains("\"w\":160"), "{mid_s}");
    assert!(mid_s.contains("\"bufLen\":1"), "{mid_s}");
    assert!(mid_s.contains("\"bufEnd\":4"), "{mid_s}");
    assert!(mid_s.contains("\"play\""), "{mid_s}");
    assert!(mid_s.contains("\"timeupdate\""), "{mid_s}");

    // Seek, pause, loop=false reach end, then test out-of-range volume throws RangeError.
    let tail_s = rt
        .eval(
            "
            var v = document.getElementById('v');
            v.currentTime = 2.5;
            var tAfterSeek = v.currentTime;
            v.pause();
            var pausedAfter = v.paused;
            v.play();
            JSON.stringify({ tAfterSeek: tAfterSeek, pausedAfter: pausedAfter });
            ",
            "media_tests.js",
        )
        .expect("seek and pause");
    assert!(tail_s.contains("\"tAfterSeek\":2.5"), "{tail_s}");
    assert!(tail_s.contains("\"pausedAfter\":true"), "{tail_s}");
    // WHATWG HTML §4.8.11.7: the seek completes in a task, so `seeked` is queued, not fired
    // inside the `currentTime` setter.
    rt.run_microtasks().expect("microtasks");

    let _ = rt.run_until(base + 4000);
    let end_s = rt
        .eval(
            "
            var v = document.getElementById('v');
            var volErr = false;
            try { v.volume = 1.5; } catch (e) { volErr = true; }
            JSON.stringify({
                ended: v.ended,
                paused: v.paused,
                cur: v.currentTime,
                volErr: volErr,
                log: __log,
            });
            ",
            "media_tests.js",
        )
        .expect("ended state");
    assert!(end_s.contains("\"ended\":true"), "{end_s}");
    assert!(end_s.contains("\"cur\":4"), "{end_s}");
    assert!(end_s.contains("\"volErr\":true"), "{end_s}");
    assert!(end_s.contains("\"seeking\""), "{end_s}");
    assert!(end_s.contains("\"seeked\""), "{end_s}");
    assert!(end_s.contains("\"ended\""), "{end_s}");
}

#[test]
fn source_child_selection_picks_first_playable_source() {
    let mut rt = JsRuntime::new().expect("runtime");
    let doc = parse_document(
        "<!doctype html><html><body>\
         <video id='v'>\
           <source src='nope.mp4' type='video/mp4; codecs=\"avc1\"'>\
           <source src='ok.webm' type='video/webm; codecs=\"vp8\"'>\
         </video>\
         </body></html>",
        false,
    );
    *rt.document_mut() = doc;

    let res = rt
        .eval("document.getElementById('v').currentSrc", "media_tests.js")
        .expect("currentSrc");
    assert_eq!(res, "ok.webm");
}
