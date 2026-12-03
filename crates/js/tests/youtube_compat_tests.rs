//! TDD tests for YouTube player Web APIs (Task 10):
//! `requestVideoFrameCallback`, `MediaCapabilities`, `TextTrack`/`VTTCue`,
//! `PictureInPicture`, and `Fullscreen`.

#![cfg(feature = "js")]

use std::time::Duration;

use megi_html::parse_document;
use megi_js::runtime::JsRuntime;

#[test]
fn youtube_player_apis_work_without_undefined_gaps() {
    megi_js::set_external_media_codecs(true);
    let mut rt = JsRuntime::new().expect("runtime");
    *rt.document_mut() = parse_document(
        "<!doctype html><html><body><video id='v' width='640' height='360'></video></body></html>",
        false,
    );

    rt.eval(
        r#"
        (function () {
          var v = document.getElementById('v');
          globalThis.__ytCompat = {};

          // 1. requestVideoFrameCallback + cancelVideoFrameCallback
          var rvfcCalls = 0;
          var cbId1 = v.requestVideoFrameCallback(function (now, meta) {
            rvfcCalls++;
            globalThis.__ytCompat.rvfcMeta = {
              hasNow: typeof now === 'number',
              hasMediaTime: typeof meta.mediaTime === 'number',
              hasPresentedFrames: typeof meta.presentedFrames === 'number',
            };
          });
          var cbId2 = v.requestVideoFrameCallback(function () { rvfcCalls += 100; });
          v.cancelVideoFrameCallback(cbId2);
          globalThis.__ytCompat.rvfcScheduled = (typeof cbId1 === 'number' && typeof cbId2 === 'number');
          globalThis.__rvfcCount = function () { return rvfcCalls; };

          // 2. TextTrack / addTextTrack / VTTCue
          var track = v.addTextTrack('captions', 'English', 'en');
          track.mode = 'showing';
          track.addCue(new VTTCue(0, 5, 'Hello YouTube'));
          globalThis.__ytCompat.tracksLen = v.textTracks.length;
          globalThis.__ytCompat.cueText = track.cues[0].text;

          // 3. Fullscreen
          globalThis.__ytCompat.fsEnabled = document.fullscreenEnabled;
          v.requestFullscreen().then(function () {
            globalThis.__ytCompat.fsAfterReq = (document.fullscreenElement === v);
            return document.exitFullscreen();
          }).then(function () {
            globalThis.__ytCompat.fsAfterExit = (document.fullscreenElement === null);
          });

          // 4. Picture-in-Picture
          globalThis.__ytCompat.pipEnabled = document.pictureInPictureEnabled;
          v.requestPictureInPicture().then(function (win) {
            globalThis.__ytCompat.pipWinOk = (typeof win.width === 'number' && document.pictureInPictureElement === v);
            return document.exitPictureInPicture();
          }).then(function () {
            globalThis.__ytCompat.pipAfterExit = (document.pictureInPictureElement === null);
          });

          // 5. MediaCapabilities.decodingInfo
          Promise.all([
            navigator.mediaCapabilities.decodingInfo({
              type: 'media-source',
              video: { contentType: 'video/webm; codecs="vp9"', width: 1280, height: 720, bitrate: 1000000, framerate: 30 }
            }),
            navigator.mediaCapabilities.decodingInfo({
              type: 'media-source',
              video: { contentType: 'video/mp4; codecs="invalid-codec"', width: 1280, height: 720, bitrate: 1000000, framerate: 30 }
            }),
          ]).then(function (res) {
            globalThis.__ytCompat.vp9Supported = res[0].supported;
            globalThis.__ytCompat.badSupported = res[1].supported;
          });
        })();
        "#,
        "yt_compat.js",
    )
    .expect("eval");

    rt.advance(Duration::from_millis(40)).expect("advance");
    rt.run_microtasks().expect("microtasks");

    let json = rt
        .eval(
            "JSON.stringify(Object.assign({}, globalThis.__ytCompat, { rvfcCalls: globalThis.__rvfcCount() }))",
            "yt_compat_read.js",
        )
        .expect("read");

    assert!(json.contains("\"rvfcScheduled\":true"), "{json}");
    assert!(json.contains("\"rvfcCalls\":1"), "{json}");
    assert!(json.contains("\"tracksLen\":1"), "{json}");
    assert!(json.contains("\"cueText\":\"Hello YouTube\""), "{json}");
    assert!(json.contains("\"fsEnabled\":true"), "{json}");
    assert!(json.contains("\"fsAfterReq\":true"), "{json}");
    assert!(json.contains("\"fsAfterExit\":true"), "{json}");
    assert!(json.contains("\"pipEnabled\":true"), "{json}");
    assert!(json.contains("\"pipWinOk\":true"), "{json}");
    assert!(json.contains("\"pipAfterExit\":true"), "{json}");
    assert!(json.contains("\"vp9Supported\":true"), "{json}");
    assert!(json.contains("\"badSupported\":false"), "{json}");
}

#[test]
fn window_constructor_and_wheel_event_exist_for_youtube_polymer() {
    let mut rt = JsRuntime::new().expect("runtime");
    let out = rt
        .eval(
            r#"
            (function () {
              var hasWindow = typeof Window === 'function';
              var isInstance = globalThis instanceof Window;
              var w = new WheelEvent('wheel', { deltaY: 120, bubbles: true });
              return JSON.stringify({
                hasWindow: hasWindow,
                isInstance: isInstance,
                wheelType: w.type,
                deltaY: w.deltaY,
                wheelIsEvent: w instanceof Event
              });
            })();
            "#,
            "window_wheel.js",
        )
        .expect("eval");
    assert!(out.contains("\"hasWindow\":true"), "{out}");
    assert!(out.contains("\"isInstance\":true"), "{out}");
    assert!(out.contains("\"wheelType\":\"wheel\""), "{out}");
    assert!(out.contains("\"deltaY\":120"), "{out}");
    assert!(out.contains("\"wheelIsEvent\":true"), "{out}");
}

#[test]
fn polymer_dom_prototypes_and_script_src_url_reflection() {
    let doc = parse_document(
        "<!doctype html><html><body><script id='s1' src='/s/player/05692067/player_ias.vflset/es_ES/annotations_module.js'></script><script id='s2'></script><div id='host'></div></body></html>",
        false,
    );
    let mut rt = JsRuntime::with_document(
        doc,
        "https://www.youtube.com/watch?v=jNQXAC9IVRw".to_owned(),
    )
    .expect("runtime");

    let out = rt
        .eval(
            r#"
            (function () {
              var s1 = document.getElementById('s1');
              var s2 = document.getElementById('s2');
              var host = document.getElementById('host');
              var shadow = host.attachShadow({ mode: 'open' });
              var resolvedFromSrc = new URL(s1.src).href;
              return JSON.stringify({
                hasNodeGetRootNode: typeof Node.prototype.getRootNode === 'function',
                elemProtoInheritsNode: Node.prototype.isPrototypeOf(Element.prototype),
                fragProtoInheritsNode: Node.prototype.isPrototypeOf(DocumentFragment.prototype),
                shadowProtoInheritsNode: Node.prototype.isPrototypeOf(ShadowRoot.prototype),
                elemIsNode: host instanceof Node,
                shadowIsNode: shadow instanceof Node,
                elemAppendChildIsFn: typeof Element.prototype.appendChild === 'function',
                elemSetAttrIsFn: typeof Element.prototype.setAttribute === 'function',
                elemQuerySelectorIsFn: typeof Element.prototype.querySelector === 'function',
                eventTargetAddListenerIsFn: typeof EventTarget.prototype.addEventListener === 'function',
                divBaseUri: host.baseURI,
                s1Src: s1.src,
                s1Attr: s1.getAttribute('src'),
                s2Src: s2.src,
                resolvedFromSrc: resolvedFromSrc,
              });
            })();
            "#,
            "polymer_dom_src.js",
        )
        .expect("eval");

    assert!(out.contains("\"hasNodeGetRootNode\":true"), "{out}");
    assert!(out.contains("\"elemProtoInheritsNode\":true"), "{out}");
    assert!(out.contains("\"fragProtoInheritsNode\":true"), "{out}");
    assert!(out.contains("\"shadowProtoInheritsNode\":true"), "{out}");
    assert!(out.contains("\"elemIsNode\":true"), "{out}");
    assert!(out.contains("\"shadowIsNode\":true"), "{out}");
    assert!(out.contains("\"elemAppendChildIsFn\":true"), "{out}");
    assert!(out.contains("\"elemSetAttrIsFn\":true"), "{out}");
    assert!(out.contains("\"elemQuerySelectorIsFn\":true"), "{out}");
    assert!(out.contains("\"eventTargetAddListenerIsFn\":true"), "{out}");
    assert!(
        out.contains("\"divBaseUri\":\"https://www.youtube.com/watch?v=jNQXAC9IVRw\""),
        "{out}"
    );
    assert!(
        out.contains("\"s1Src\":\"https://www.youtube.com/s/player/05692067/player_ias.vflset/es_ES/annotations_module.js\""),
        "{out}"
    );
    assert!(
        out.contains(
            "\"s1Attr\":\"/s/player/05692067/player_ias.vflset/es_ES/annotations_module.js\""
        ),
        "{out}"
    );
    assert!(out.contains("\"s2Src\":\"\""), "{out}");
}
