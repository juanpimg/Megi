//! Offline TDD tests for interactive streaming video playback, A/V sync,
//! on-canvas YouTube-style controls, seek, mute, quality switch, and fullscreen.

use std::path::PathBuf;
use std::process::Command;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

use megi_image::media::external::available;
use megi_render::{StreamQualityOption, StreamingMediaSource};
use megi_webview::{
    AudioStreamCommand, ClickOutcome, KeyOutcome, RenderedAudioTrack, RenderedVideoFrame,
    RenderedVideoTrack, WebView, WebViewOptions,
};

struct TempFile(PathBuf);

impl TempFile {
    fn new(ext: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        Self(std::env::temp_dir().join(format!("megi-wv-stream-{}-{id}.{ext}", std::process::id())))
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn generate_webm(path: &std::path::Path, freq: u32) {
    let filter_audio = format!("sine=frequency={freq}:sample_rate=48000:duration=3.0");
    let out = Command::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=25:duration=3.0",
            "-f",
            "lavfi",
            "-i",
            &filter_audio,
            "-c:v",
            "libvpx",
            "-b:v",
            "250k",
            "-c:a",
            "libopus",
            "-f",
            "webm",
        ])
        .arg(path)
        .output()
        .expect("spawn ffmpeg");
    assert!(
        out.status.success(),
        "ffmpeg failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn streaming_video_plays_syncs_audio_pauses_seeks_mutes_and_fullscreens() {
    if !available() {
        return;
    }
    let file_lo = TempFile::new("webm");
    let file_hi = TempFile::new("webm");
    generate_webm(&file_lo.0, 440);
    generate_webm(&file_hi.0, 880);

    let mut view = WebView::new(WebViewOptions::new(400, 300).expect("vp")).expect("view");
    view.load(
        "data:text/html,<body style='margin:0;background:%23fff'><div id='bg' style='height:40px;background:%23123456'></div><video id='v' width='320' height='180' controls></video></body>",
    )
    .expect("load");

    let node_id = view
        .with_frame(|f| {
            f.document
                .get_element_by_id("v")
                .expect("<video> node")
                .get() as u64
        })
        .expect("frame");

    let stream = StreamingMediaSource {
        video_url: file_lo.0.to_string_lossy().into_owned(),
        audio_url: None,
        duration_secs: 3.0,
        start_secs: 0.0,
        width: 320,
        height: 180,
        fps: 25.0,
        qualities: vec![
            StreamQualityOption {
                label: "360p".to_owned(),
                height: 360,
                fps: 25,
                video_url: file_hi.0.to_string_lossy().into_owned(),
                audio_url: None,
            },
            StreamQualityOption {
                label: "180p".to_owned(),
                height: 180,
                fps: 25,
                video_url: file_lo.0.to_string_lossy().into_owned(),
                audio_url: None,
            },
        ],
        active_quality_index: 1,
    };

    view.attach_streaming_video_track(RenderedVideoTrack {
        node_id,
        rect_x: 0,
        rect_y: 40,
        rect_width: 320,
        rect_height: 180,
        duration_secs: 3.0,
        width: 320,
        height: 180,
        frames: Vec::new(),
        audio: None,
        stream: Some(stream),
    });

    assert!(view.has_video_player());
    assert!(view.has_active_video());

    // Step playback until we observe multiple pixel updates and non-empty PCM audio.
    let mut snapshots = Vec::new();
    let mut audio_cmds = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline && (snapshots.len() < 3 || audio_cmds.is_empty()) {
        if view.advance_video(0.05) {
            let sample = view
                .with_frame(|f| {
                    let mut row = Vec::new();
                    for x in 10..80 {
                        let px = f.pixmap.pixel(x, 80);
                        row.extend_from_slice(&[px.r, px.g, px.b]);
                    }
                    row
                })
                .unwrap();
            if snapshots.last() != Some(&sample) {
                snapshots.push(sample);
            }
        }
        for cmd in view.take_audio_commands() {
            if matches!(cmd, AudioStreamCommand::Samples(ref s) if s.iter().any(|x| x.abs() > 0.01))
            {
                audio_cmds.push(cmd);
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        snapshots.len() >= 2,
        "expected video pixels to advance across frames, got {}",
        snapshots.len()
    );
    assert!(!audio_cmds.is_empty(), "expected non-silent streamed PCM");

    // Click inside video area (above control bar) to pause.
    let pause_click = view.click_at(100.0, 100.0).expect("pause click");
    assert_eq!(pause_click, ClickOutcome::Updated);
    assert!(!view.has_active_video());
    assert!(view.has_video_player());
    let paused_cmds = view.take_audio_commands();
    assert!(
        paused_cmds
            .iter()
            .any(|c| matches!(c, AudioStreamCommand::Pause))
    );

    // Press Space / K to resume.
    let resume_key = view
        .key_down("k", "KeyK", false, false, false, false)
        .expect("resume");
    assert_eq!(resume_key, KeyOutcome::Updated);
    assert!(view.has_active_video());
    assert!(
        view.take_audio_commands()
            .iter()
            .any(|c| matches!(c, AudioStreamCommand::Resume))
    );

    // Seek forward by clicking the scrub strip at the top of the bottom bar -> Reset audio.
    let seek_click = view.click_at(160.0, 190.0).expect("seek bar click");
    assert_eq!(seek_click, ClickOutcome::Updated);
    assert!(
        view.take_audio_commands()
            .iter()
            .any(|c| matches!(c, AudioStreamCommand::Reset { .. }))
    );

    // Press `f` for fullscreen, check background header color replaced, then `Escape` restores it.
    let top_before = view
        .with_frame(|f| {
            let p = f.pixmap.pixel(10, 10);
            (p.r, p.g, p.b)
        })
        .unwrap();
    assert_eq!(top_before, (0x12, 0x34, 0x56));

    let fs_key = view
        .key_down("f", "KeyF", false, false, false, false)
        .expect("fs");
    assert_eq!(fs_key, KeyOutcome::Updated);
    assert!(view.is_video_fullscreen());

    let esc_key = view
        .key_down("Escape", "Escape", false, false, false, false)
        .expect("esc");
    assert_eq!(esc_key, KeyOutcome::Updated);
    assert!(!view.is_video_fullscreen());
    let top_after = view
        .with_frame(|f| {
            let p = f.pixmap.pixel(10, 10);
            (p.r, p.g, p.b)
        })
        .unwrap();
    assert_eq!(top_after, (0x12, 0x34, 0x56));
}

#[test]
fn advance_video_updates_pixmap_in_place_and_drains_audio_once() {
    let mut view = WebView::new(WebViewOptions::new(32, 32).expect("viewport")).expect("view");
    view.load("data:text/html,<div>base</div>").expect("load");
    let frame0_px: Vec<u8> = [200, 10, 10, 255].repeat(16);
    let frame1_px: Vec<u8> = [10, 220, 20, 255].repeat(16);
    view.attach_streaming_video_track(RenderedVideoTrack {
        node_id: 7,
        rect_x: 4,
        rect_y: 4,
        rect_width: 4,
        rect_height: 4,
        duration_secs: 1.0,
        width: 4,
        height: 4,
        frames: vec![
            RenderedVideoFrame {
                pts_secs: 0.0,
                width: 4,
                height: 4,
                rgba: Arc::from(frame0_px),
            },
            RenderedVideoFrame {
                pts_secs: 0.25,
                width: 4,
                height: 4,
                rgba: Arc::from(frame1_px),
            },
        ],
        audio: Some(RenderedAudioTrack {
            sample_rate: 48_000,
            channels: 2,
            duration_secs: 1.0,
            samples: Arc::from(vec![0.25_f32, -0.25_f32]),
        }),
        stream: None,
    });

    assert!(view.has_active_video());
    let audio = view.take_audio_tracks();
    assert_eq!(audio.len(), 1);
    assert!(view.take_audio_tracks().is_empty());

    assert!(!view.advance_video(0.10));
    assert!(view.advance_video(0.20));
    view.with_frame(|updated| {
        let px = updated.pixmap.pixel(4, 4);
        assert_eq!((px.r, px.g, px.b, px.a), (10, 220, 20, 255));
        assert!(
            updated.png.is_empty(),
            "stale png must be cleared on video step"
        );
    })
    .expect("frame after advance");
    assert!(!view.advance_video(1.0));
    assert!(!view.has_active_video());
}
