//! TDD test for the JS mirror of the `canPlayType` table (`crates/js/src/runtime/media/ops.rs`).
//!
//! The crates are DAG siblings, so the table is duplicated rather than imported; both copies
//! must answer identically to what the decoder pipeline actually does, otherwise script is
//! told a different story than the renderer.

#![cfg(feature = "js")]

use megi_html::parse_document;
use megi_js::runtime::JsRuntime;

fn can_play_table() -> String {
    let mut rt = JsRuntime::new().expect("runtime");
    let doc = parse_document(
        "<!doctype html><html><body><video id='v'></video></body></html>",
        false,
    );
    *rt.document_mut() = doc;
    rt.eval(
        "
        var v = document.getElementById('v');
        JSON.stringify([
            v.canPlayType('video/webm; codecs=\"vp8\"'),
            v.canPlayType('video/webm; codecs=\"vp8.0\"'),
            v.canPlayType('video/webm; codecs=\"vp8, opus\"'),
            v.canPlayType('video/webm'),
            v.canPlayType('video/webm; codecs=\"vp9\"')
        ]);
        ",
        "can_play.js",
    )
    .expect("eval canPlayType")
}

#[test]
fn js_can_play_type_matches_the_decoder_table() {
    assert_eq!(
        can_play_table(),
        r#"["probably","probably","","maybe",""]"#,
        "canvas table drifted from megi_image::media::can_play_type"
    );
}
