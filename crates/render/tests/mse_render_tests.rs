//! TDD tests for Task 4: rendering MSE `<video>` frames at `currentTime`.

#![cfg(feature = "js")]

use megi_image::media::mux_webm_vp8;
use megi_render::{RenderOptions, Viewport, render_url};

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

fn render_mse_at(seek_secs: f64, webm_b64: &str) -> Vec<u8> {
    let data_url = format!(
        "data:text/html,<!doctype html><html><body style='margin:0;background:white'>\
         <video id='v' width='80' height='60'></video>\
         <script>(function(){{\
         var bin=atob('{webm_b64}');\
         var bytes=new Uint8Array(bin.length);\
         for(var i=0;i<bin.length;i++)bytes[i]=bin.charCodeAt(i);\
         var v=document.getElementById('v');\
         var ms=new MediaSource();\
         ms.addEventListener('sourceopen',function(){{\
           var sb=ms.addSourceBuffer('video/webm; codecs=\"vp8\"');\
           sb.addEventListener('updateend',function(){{\
             ms.endOfStream();\
             v.currentTime={seek_secs};\
           }});\
           sb.appendBuffer(bytes);\
         }});\
         v.src=URL.createObjectURL(ms);\
         }})();</script></body></html>"
    );
    let out = render_url(
        &data_url,
        &RenderOptions {
            viewport: Viewport::new(160, 120).expect("viewport"),
            no_network: true,
            ..RenderOptions::default()
        },
    )
    .expect("render html");
    assert_eq!(out.stats.console_errors, 0, "{:?}", out.stats.console);
    out.png
}

#[test]
fn render_mse_video_composites_distinct_frames_at_current_time() {
    let webm = mux_webm_vp8(
        64,
        64,
        2000,
        &[
            (0, extract_vp8_chunk(LOSSY_WEBP)),
            (1000, extract_vp8_chunk(PHOTO_WEBP)),
        ],
    );
    let b64 = base64_encode(&webm);

    let png_t0 = render_mse_at(0.0, &b64);
    let png_t1 = render_mse_at(1.25, &b64);

    assert_ne!(
        png_t0, png_t1,
        "frame at t=0.0 and frame at t=1.25 must produce distinct pixels"
    );

    let blank = render_url(
        "data:text/html,<!doctype html><html><body style='margin:0;background:white'></body></html>",
        &RenderOptions {
            viewport: Viewport::new(160, 120).expect("viewport"),
            no_network: true,
            ..RenderOptions::default()
        },
    )
    .expect("blank");
    assert_ne!(png_t0, blank.png, "t=0.0 MSE video must paint pixels");
    assert_ne!(png_t1, blank.png, "t=1.25 MSE video must paint pixels");
}
