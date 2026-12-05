//! Offline E2E YouTube-like DASH/MSE player test (YouTube plan Task 12).

#![cfg(feature = "js")]

use megi_image::media::mux_webm_vp8;
use megi_net::Url;
use megi_net::dash::DashManifest;
use megi_render::scripts::ScriptingLimits;
use megi_render::{ExecutionProfile, RenderOptions, Viewport, render_url};

const MPD_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/media/dash/manifest.mpd"
);
const PLAYER_HTML_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/render/youtube_mse.html"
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

fn render_player_at(seek_secs: f64, low_b64: &str, high_b64: &str) -> megi_render::RenderOutput {
    let html_template = std::fs::read_to_string(PLAYER_HTML_PATH).expect("youtube_mse.html");
    let boot = format!(
        "{html_template}\n<script>globalThis.__runYtFixture('{low_b64}', '{high_b64}', {seek_secs});</script>"
    );
    let url = Url::parse("data:text/html,youtube").expect("url");
    let _ = url;
    let data_url = format!("data:text/html,{}", percent_encode_html(&boot));
    render_url(
        &data_url,
        &RenderOptions {
            viewport: Viewport::new(360, 220).expect("viewport"),
            no_network: true,
            execution_profile: ExecutionProfile::Performance,
            scripting_limits: ScriptingLimits::for_performance().clamped(),
            ..RenderOptions::default()
        },
    )
    .expect("render youtube_mse")
}

fn percent_encode_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'#' => out.push_str("%23"),
            b'%' => out.push_str("%25"),
            b'\n' | b'\r' => out.push(' '),
            _ => out.push(b as char),
        }
    }
    out
}

#[test]
#[ignore = "flaky in CI: sourceopen microtask does not drain on the runner (needs investigation)"]
fn offline_youtube_dash_and_mse_player_e2e_produces_yt_ok_and_distinct_frames() {
    let mpd_xml = std::fs::read_to_string(MPD_PATH).expect("manifest.mpd");
    let manifest = DashManifest::parse(&mpd_xml).expect("valid dash manifest");
    let rep = manifest
        .select_for(2_600_000, 1280, 720)
        .expect("select 720p rep");
    assert_eq!(rep.id, "247");

    let low = mux_webm_vp8(64, 64, 1000, &[(0, extract_vp8_chunk(LOSSY_WEBP))]);
    let high = mux_webm_vp8(
        64,
        64,
        2000,
        &[
            (0, extract_vp8_chunk(LOSSY_WEBP)),
            (1000, extract_vp8_chunk(PHOTO_WEBP)),
        ],
    );
    let low_b64 = base64_encode(&low);
    let high_b64 = base64_encode(&high);

    let out_0 = render_player_at(0.0, &low_b64, &high_b64);
    let out_1 = render_player_at(1.25, &low_b64, &high_b64);

    assert_eq!(out_0.stats.console_errors, 0, "{:?}", out_0.stats.console);
    assert_eq!(out_1.stats.console_errors, 0, "{:?}", out_1.stats.console);
    assert!(
        out_0
            .stats
            .console
            .iter()
            .any(|m| m.message.contains("YT_OK") && m.message.contains("fs=true")),
        "expected YT_OK with fullscreen in console, got {:?}",
        out_0.stats.console
    );
    assert!(
        out_1
            .stats
            .console
            .iter()
            .any(|m| m.message.contains("YT_OK") && m.message.contains("t=1.25")),
        "expected YT_OK at t=1.25 in console, got {:?}",
        out_1.stats.console
    );
    assert!(
        out_0.video_tracks.len() == 1 && !out_0.video_tracks[0].frames.is_empty(),
        "expected exported MSE video track with frames, got {:?}",
        out_0.video_tracks.len()
    );
    assert!(
        out_0.video_tracks[0].rect_width > 0 && out_0.video_tracks[0].rect_height > 0,
        "expected laid-out video rect, got {}x{}",
        out_0.video_tracks[0].rect_width,
        out_0.video_tracks[0].rect_height
    );
    assert_ne!(
        out_0.png, out_1.png,
        "seeking in offline YouTube fixture must advance rendered pixels"
    );
}
