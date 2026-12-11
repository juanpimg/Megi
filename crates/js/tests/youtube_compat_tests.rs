//! TDD tests for YouTube player Web APIs (Task 10):
//! `requestVideoFrameCallback`, `MediaCapabilities`, `TextTrack`/`VTTCue`,
//! `PictureInPicture`, and `Fullscreen`.

#![cfg(all(feature = "js", feature = "boa-tests"))]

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

#[test]
fn webaudio_and_mediasession_apis_exist_for_the_youtube_player() {
    let mut rt = JsRuntime::new().expect("runtime");
    rt.eval(
        r#"
        (function () {
          var out = { };
          out.audioContextFn = typeof AudioContext === 'function';
          out.offlineAudioContextFn = typeof OfflineAudioContext === 'function';
          out.webkitAudioContextFn = typeof webkitAudioContext === 'function';
          out.mediaSessionObj = typeof navigator.mediaSession === 'object';
          out.metadataFn = typeof MediaMetadata === 'function';

          var ctx = new AudioContext();
          var gain = ctx.createGain();
          out.gainConnected = (gain.connect(ctx.destination) === ctx.destination);
          out.gainValue = gain.gain.value;
          out.currentTime = typeof ctx.currentTime === 'number';
          out.sampleRate = ctx.sampleRate;
          out.state = ctx.state;

          var buffer = ctx.createBuffer(1, 1024, 48000);
          var data = buffer.getChannelData(0);
          out.channelLength = data.length;
          data[0] = 0.5;
          out.channelRoundTrip = buffer.getChannelData(0)[0] === 0.5;
          out.bufferDuration = Math.round(buffer.duration * 1000);

          var analyser = ctx.createAnalyser();
          analyser.fftSize = 512;
          out.binCount = analyser.frequencyBinCount;
          var spectrum = new Float32Array(analyser.frequencyBinCount);
          analyser.getFloatFrequencyData(spectrum);
          out.spectrumIsNumber = typeof spectrum[0] === 'number';

          var osc = ctx.createOscillator();
          out.oscStarted = (osc.start(0), osc.stop(1), true);
          out.mediaElementSource = typeof ctx.createMediaElementSource(document.createElement('video')) === 'object';

          navigator.mediaSession.metadata = new MediaMetadata({
            title: 'Video', artist: 'Channel', album: 'Album',
            artwork: [{ src: 'https://i.ytimg.com/vi/x/hqdefault.jpg', sizes: '480x360', type: 'image/jpeg' }]
          });
          out.metadataTitle = navigator.mediaSession.metadata.title;
          var handled = false;
          navigator.mediaSession.setActionHandler('play', function () { handled = true; });
          globalThis.__megiMediaSessionInvoke('play');
          out.actionHandled = handled;
          navigator.mediaSession.playbackState = 'playing';
          navigator.mediaSession.setPositionState({ duration: 100, position: 5, playbackRate: 1 });
          out.position = navigator.mediaSession.positionState.position;
          out.playbackState = navigator.mediaSession.playbackState;

          // decodeAudioData with synthetic 16-bit PCM WAV (44-byte header + 8 mono samples).
          var wav = new Uint8Array(60);
          var w8 = function (off, v, n) { for (var i = 0; i < n; i++) wav[off + i] = (v >>> (8 * i)) & 0xff; };
          [82, 73, 70, 70].forEach(function (b, i) { wav[i] = b; });
          w8(4, 44, 4);
          [87, 65, 86, 69].forEach(function (b, i) { wav[8 + i] = b; });
          [102, 109, 116, 32].forEach(function (b, i) { wav[12 + i] = b; });
          w8(16, 16, 4); w8(20, 1, 2); w8(22, 1, 2);
          w8(24, 8000, 4); w8(28, 16000, 4); w8(32, 2, 2); w8(34, 16, 2);
          [100, 97, 116, 97].forEach(function (b, i) { wav[36 + i] = b; });
          w8(40, 16, 4);
          for (var s = 0; s < 8; s++) w8(44 + s * 2, s * 1000, 2);
          globalThis.__ytAudioResult = out;
          ctx.decodeAudioData(wav.buffer).then(function (decoded) {
            out.decodedRate = decoded.sampleRate;
            out.decodedLength = decoded.length;
            out.decodedSample = decoded.getChannelData(0)[3];
          }, function (err) {
            out.decodeError = String(err && err.name);
          });
        })();
        "#,
        "webaudio_mediasession.js",
    )
    .expect("eval");

    rt.run_microtasks().expect("microtasks");
    let json = rt
        .eval("JSON.stringify(globalThis.__ytAudioResult)", "read.js")
        .expect("read");

    assert!(json.contains("\"audioContextFn\":true"), "{json}");
    assert!(json.contains("\"offlineAudioContextFn\":true"), "{json}");
    assert!(json.contains("\"webkitAudioContextFn\":true"), "{json}");
    assert!(json.contains("\"mediaSessionObj\":true"), "{json}");
    assert!(json.contains("\"metadataFn\":true"), "{json}");
    assert!(json.contains("\"gainConnected\":true"), "{json}");
    assert!(json.contains("\"gainValue\":1"), "{json}");
    assert!(json.contains("\"currentTime\":true"), "{json}");
    assert!(json.contains("\"sampleRate\":48000"), "{json}");
    assert!(json.contains("\"state\":\"running\""), "{json}");
    assert!(json.contains("\"channelLength\":1024"), "{json}");
    assert!(json.contains("\"channelRoundTrip\":true"), "{json}");
    assert!(json.contains("\"bufferDuration\":21"), "{json}");
    assert!(json.contains("\"binCount\":256"), "{json}");
    assert!(json.contains("\"spectrumIsNumber\":true"), "{json}");
    assert!(json.contains("\"oscStarted\":true"), "{json}");
    assert!(json.contains("\"mediaElementSource\":true"), "{json}");
    assert!(json.contains("\"metadataTitle\":\"Video\""), "{json}");
    assert!(json.contains("\"actionHandled\":true"), "{json}");
    assert!(json.contains("\"position\":5"), "{json}");
    assert!(json.contains("\"playbackState\":\"playing\""), "{json}");
    assert!(json.contains("\"decodedRate\":8000"), "{json}");
    assert!(json.contains("\"decodedLength\":8"), "{json}");
}
