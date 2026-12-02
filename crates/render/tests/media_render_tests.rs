//! M6#6 end-to-end free-codec media decoding, JS `HTMLMediaElement` plumbing,
//! seeking, and deterministic PNG compositing tests.

#![cfg(feature = "js")]

use std::fmt::Write as _;

use megi_image::media::mux_webm_vp8;
use megi_render::{RenderOptions, Viewport, render_url};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/render/media_video.html"
);
const LOSSY_WEBP: &[u8] = include_bytes!("../../image/tests/fixtures/webp/lossy.webp");
const PHOTO_WEBP: &[u8] = include_bytes!("../../image/tests/fixtures/webp/photo_lossy_q75.webp");

fn extract_vp8_chunk(webp: &[u8]) -> &[u8] {
    let mut pos = 12usize;
    while pos + 8 <= webp.len() {
        let tag = &webp[pos..pos + 4];
        let size = u32::from_le_bytes(webp[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let data = &webp[pos + 8..pos + 8 + size];
        if tag == b"VP8 " {
            return data;
        }
        pos += 8 + size + (size & 1);
    }
    panic!("missing VP8 chunk");
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(b2 & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[test]
fn render_video_and_audio_e2e_decodes_vp8_seeks_and_is_deterministic() {
    // 1. Offline fixture file render_url determinism + real console metrics.
    let path = std::fs::canonicalize(FIXTURE).expect("canonical media_video.html path");
    let url = format!("file://{}", path.display());
    let viewport = Viewport::new(360, 240).expect("viewport");

    let first = render_url(
        &url,
        &RenderOptions {
            viewport,
            no_network: true,
            ..RenderOptions::default()
        },
    )
    .expect("first fixture render");
    assert_eq!(first.stats.console_errors, 0, "{:?}", first.stats.console);
    assert!(
        first
            .stats
            .console
            .iter()
            .any(|line| line.message.contains("MEDIA_OK")),
        "expected MEDIA_OK in fixture console, got {:?}",
        first.stats.console
    );
    let second = render_url(
        &url,
        &RenderOptions {
            viewport,
            no_network: true,
            ..RenderOptions::default()
        },
    )
    .expect("second fixture render");
    assert_eq!(
        first.png, second.png,
        "media_video PNG must be deterministic"
    );

    // 2. Two-frame WebM+VP8 seek updates rendered frame pixels deterministically.
    let vp8_1 = extract_vp8_chunk(LOSSY_WEBP);
    let vp8_2 = extract_vp8_chunk(PHOTO_WEBP);
    let webm = mux_webm_vp8(64, 64, 2000, &[(0, vp8_1), (1000, vp8_2)]);
    let b64 = base64_encode(&webm);

    let make_doc = |seek_js: &str| {
        let mut html = String::new();
        let _ = write!(
            html,
            "data:text/html,<!doctype html><html><body style='margin:0;background:white'>\
             <video id='v' src='data:video/webm;base64,{b64}' width='120' height='90'></video>\
             <script>var v=document.getElementById('v');{seek_js}\
             console.log('V='+v.videoWidth+'x'+v.videoHeight+'@'+v.currentTime+' dur='+v.duration);</script>\
             </body></html>"
        );
        html
    };

    let render_at_0 = render_url(
        &make_doc(""),
        &RenderOptions {
            viewport: Viewport::new(160, 120).unwrap(),
            no_network: true,
            ..RenderOptions::default()
        },
    )
    .expect("render t=0");
    let render_at_1 = render_url(
        &make_doc("v.currentTime = 1.25;"),
        &RenderOptions {
            viewport: Viewport::new(160, 120).unwrap(),
            no_network: true,
            ..RenderOptions::default()
        },
    )
    .expect("render t=1.25");

    assert!(
        render_at_0
            .stats
            .console
            .iter()
            .any(|c| c.message.contains("x64@0 dur=2")),
        "unexpected console {:?}",
        render_at_0.stats.console
    );
    assert!(
        render_at_1
            .stats
            .console
            .iter()
            .any(|c| c.message.contains("@1.25")),
        "unexpected console {:?}",
        render_at_1.stats.console
    );
    assert_ne!(
        render_at_0.png, render_at_1.png,
        "seeking to second VP8 keyframe must visibly update rendered video pixels"
    );
}

#[test]
fn render_vp9_opus_webm_through_the_ffmpeg_backend() {
    if !megi_image::media::external::available() {
        eprintln!("skipping: system ffmpeg/ffprobe are not installed");
        return;
    }
    let bytes = include_bytes!("../../image/tests/fixtures/media/vp9_opus.webm");
    let b64 = base64_encode(bytes);
    let html = format!(
        "data:text/html,<!doctype html><html><body style='margin:0;background:white'>\
         <video id='v' src='data:video/webm;base64,{b64}' width='160' height='120'></video>\
         <script>var v=document.getElementById('v');\
         console.log('V='+v.videoWidth+'x'+v.videoHeight+' dur='+v.duration);</script>\
         </body></html>"
    );
    let output = render_url(
        &html,
        &RenderOptions {
            viewport: Viewport::new(200, 160).unwrap(),
            no_network: true,
            ..RenderOptions::default()
        },
    )
    .expect("render vp9/opus");
    assert_eq!(output.stats.console_errors, 0, "{:?}", output.stats.console);
    assert!(
        output
            .stats
            .console
            .iter()
            .any(|c| c.message.contains("V=160x120")),
        "unexpected console {:?}",
        output.stats.console
    );
    let non_white = output
        .pixmap
        .pixels
        .iter()
        .filter(|pixel| **pixel != megi_css::Color::WHITE)
        .count();
    assert!(non_white > 0, "the decoded VP9 frame must paint pixels");
}
