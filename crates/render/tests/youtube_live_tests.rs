//! Live YouTube playback proof: resolve a real Innertube response, fetch real
//! WebM byte ranges, append them through MSE and decode both video + audio in
//! Megi. Ignored by default because it needs network and ffmpeg.
//!
//! This is the "live nightly gate" companion of the offline DASH fixture:
//! https://www.youtube.com/watch?v=dQw4w9WgXcQ is a stable public fixture.

#![cfg(feature = "js")]

use megi_image::media::{MediaLimits, decode_media};
use megi_net::youtube::{PlayerResponse, YtClientProfile, resolve_player};
use megi_net::{ByteRange, FetchOptions};
use megi_render::scripts::ScriptingLimits;
use megi_render::{ExecutionProfile, RenderOptions, Viewport, render_url};

const VIDEO_ID: &str = "dQw4w9WgXcQ";
const PREFIX_BYTES: u64 = 65_535;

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

fn fetch_prefix(url: &str) -> Vec<u8> {
    let options = FetchOptions {
        range: Some(ByteRange::FromTo {
            start: 0,
            end: PREFIX_BYTES,
        }),
        ..FetchOptions::default()
    };
    let parsed = megi_net::Url::parse(url).expect("valid googlevideo URL");
    let response = megi_net::http::fetch(&parsed, &options).expect("range fetch");
    assert!(
        response.is_success(),
        "range fetch: {} {}",
        response.status,
        response.reason
    );
    assert!(!response.body.is_empty(), "YouTube returned no media bytes");
    response.body
}

fn fixture_html(video_b64: &str, audio_b64: &str) -> String {
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><title>Live YouTube</title></head>
<body><video id="v" width="320" height="180" controls></video><script>
(function () {{
  function bytes(b64) {{
    var bin = atob(b64), out = new Uint8Array(bin.length);
    for (var i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
  }}
  var v = document.getElementById('v');
  var ms = new MediaSource();
  ms.addEventListener('sourceopen', function () {{
    var vsb = ms.addSourceBuffer('video/webm; codecs="vp9"');
    vsb.addEventListener('updateend', function () {{
      var asb = ms.addSourceBuffer('audio/webm; codecs="opus"');
      asb.addEventListener('updateend', function () {{
        ms.endOfStream();
        v.currentTime = 0.1;
        v.requestVideoFrameCallback(function (_now, meta) {{
          console.log('YT_LIVE_OK w=' + v.videoWidth + ' h=' + v.videoHeight +
                      ' t=' + meta.mediaTime);
        }});
      }});
      asb.appendBuffer(bytes('{audio_b64}'));
    }});
    vsb.appendBuffer(bytes('{video_b64}'));
  }});
  v.src = URL.createObjectURL(ms);
}})();
</script></body></html>"#
    )
}

#[test]
#[ignore = "live YouTube network + ffmpeg required"]
fn live_youtube_webm_mse_decodes_real_video_and_audio_frames() {
    let options = FetchOptions::default();
    let player: PlayerResponse = resolve_player(VIDEO_ID, YtClientProfile::Visionos, &options)
        .expect("Innertube VisionOS player response");
    player.check_playable().expect("playable video");
    assert!(!player.video_details().title.is_empty());

    let video = player
        .adaptive_formats()
        .iter()
        .find(|f| f.itag == 244 && f.is_video())
        .expect("VP9 480p WebM format 244");
    let audio = player
        .adaptive_formats()
        .iter()
        .find(|f| f.itag == 251 && f.is_audio_only())
        .expect("Opus WebM format 251");
    let video_url = video.resolved_url().expect("direct video URL");
    let audio_url = audio.resolved_url().expect("direct audio URL");

    let video_bytes = fetch_prefix(&video_url);
    let audio_bytes = fetch_prefix(&audio_url);
    assert!(
        video_bytes.starts_with(b"\x1a\x45\xdf\xa3"),
        "WebM EBML header"
    );
    assert!(
        audio_bytes.starts_with(b"\x1a\x45\xdf\xa3"),
        "WebM EBML header"
    );

    let limits = MediaLimits::default();
    let decoded_video = decode_media(&video_bytes, &limits).expect("decode real VP9 prefix");
    assert!(
        !decoded_video.video_frames.is_empty(),
        "real YouTube VP9 prefix yielded no frames"
    );
    assert_eq!(decoded_video.video_width, 854);
    assert_eq!(decoded_video.video_height, 480);
    let decoded_audio = decode_media(&audio_bytes, &limits).expect("decode real Opus prefix");
    let audio = decoded_audio.audio.expect("Opus audio track");
    assert!(!audio.samples.is_empty(), "real Opus prefix yielded no PCM");

    let html = fixture_html(&base64_encode(&video_bytes), &base64_encode(&audio_bytes));
    let data_url = format!("data:text/html,{}", percent_encode_html(&html));
    let out = render_url(
        &data_url,
        &RenderOptions {
            viewport: Viewport::new(360, 220).expect("viewport"),
            no_network: true,
            execution_profile: ExecutionProfile::Performance,
            // The in-page base64 helper loops once per input byte; a 64 KiB
            // media prefix needs more than the default 100k per-script cap.
            scripting_limits: ScriptingLimits {
                budget: megi_render::scripts::ScriptBudget {
                    loop_iterations: 1_000_000,
                    ..ScriptingLimits::for_performance().budget
                },
                ..ScriptingLimits::for_performance().clamped()
            },
            ..RenderOptions::default()
        },
    )
    .expect("render live YouTube fixture");

    assert_eq!(out.stats.console_errors, 0, "{:?}", out.stats.console);
    assert!(
        out.stats
            .console
            .iter()
            .any(|m| m.message.contains("YT_LIVE_OK") && m.message.contains("w=854")),
        "expected real VP9 frame in console, got {:?}",
        out.stats.console
    );
}
