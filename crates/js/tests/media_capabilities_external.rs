#![cfg(feature = "js")]

//! YouTube chooses VP9/AV1 + Opus/AAC only when `MediaSource.isTypeSupported` and
//! `HTMLMediaElement.canPlayType` tell the truth. The process-isolated ffmpeg backend is
//! optional, so the host publishes its availability through
//! `megi_js::set_external_media_codecs`.

use megi_html::parse_document;
use megi_js::runtime::JsRuntime;
use megi_js::set_external_media_codecs;

fn eval(rt: &mut JsRuntime, script: &str) -> String {
    rt.eval(script, "media_capabilities.js")
        .expect("eval media capabilities")
}

#[test]
fn external_backend_flips_the_youtube_codec_capabilities() {
    set_external_media_codecs(false);
    let mut rt = JsRuntime::new().expect("runtime");
    *rt.document_mut() = parse_document(
        "<!doctype html><html><body><video id='v'></video></body></html>",
        false,
    );
    let before = eval(
        &mut rt,
        r#"
        (function () {
          var v = document.getElementById('v');
          return JSON.stringify({
            vp9Mse: MediaSource.isTypeSupported('video/webm; codecs="vp9,opus"'),
            vp9Can: v.canPlayType('video/webm; codecs="vp9,opus"'),
            h264Mse: MediaSource.isTypeSupported('video/mp4; codecs="avc1.42E01E,mp4a.40.2"')
          });
        })();
        "#,
    );
    assert!(before.contains("\"vp9Mse\":false"), "{before}");
    assert!(before.contains("\"vp9Can\":\"\""), "{before}");
    assert!(before.contains("\"h264Mse\":false"), "{before}");

    set_external_media_codecs(true);
    let after = eval(
        &mut rt,
        r#"
        (function () {
          var v = document.getElementById('v');
          return JSON.stringify({
            vp9Mse: MediaSource.isTypeSupported('video/webm; codecs="vp9,opus"'),
            vp9Can: v.canPlayType('video/webm; codecs="vp9,opus"'),
            h264Mse: MediaSource.isTypeSupported('video/mp4; codecs="avc1.42E01E,mp4a.40.2"'),
            h264Can: v.canPlayType('video/mp4; codecs="avc1.42E01E,mp4a.40.2"')
          });
        })();
        "#,
    );
    assert!(after.contains("\"vp9Mse\":true"), "{after}");
    assert!(after.contains("\"vp9Can\":\"probably\""), "{after}");
    assert!(after.contains("\"h264Mse\":true"), "{after}");
    assert!(after.contains("\"h264Can\":\"probably\""), "{after}");

    set_external_media_codecs(false);
    let mut provider_rt = JsRuntime::new().expect("provider runtime");
    *provider_rt.document_mut() = parse_document(
        "<!doctype html><html><body><video id='v'></video></body></html>",
        false,
    );
    provider_rt.set_media_decode_provider(std::sync::Arc::new(|_, _| {
        Ok(megi_js::DecodedMediaView::default())
    }));
    let host_caps = eval(
        &mut provider_rt,
        r#"JSON.stringify({
            canH264: document.getElementById('v').canPlayType('video/mp4; codecs="avc1,mp4a"'),
            mseH264: MediaSource.isTypeSupported('video/mp4; codecs="avc1,mp4a"'),
            bogus: MediaSource.isTypeSupported('video/mp4; codecs="bogus"')
        })"#,
    );
    assert!(
        host_caps.contains("\"canH264\":\"probably\""),
        "{host_caps}"
    );
    assert!(host_caps.contains("\"mseH264\":true"), "{host_caps}");
    assert!(host_caps.contains("\"bogus\":false"), "{host_caps}");
}
