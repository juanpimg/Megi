//! Offline TDD tests for bounded real-time streaming playback in [`megi_image::media::stream_player`].

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use megi_image::media::external::available;
use megi_image::media::stream_player::{StreamMediaConfig, StreamMediaSession};

struct TempFile(PathBuf);

impl TempFile {
    fn new(ext: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        Self(std::env::temp_dir().join(format!(
            "megi-stream-test-{}-{id}.{ext}",
            std::process::id()
        )))
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn generate_test_webm(path: &std::path::Path) {
    let out = Command::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x90:rate=25:duration=2.5",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=2.5",
            "-c:v",
            "libvpx",
            "-b:v",
            "200k",
            "-c:a",
            "libopus",
            "-f",
            "webm",
        ])
        .arg(path)
        .output()
        .expect("spawn ffmpeg testsrc2");
    assert!(
        out.status.success(),
        "ffmpeg fixture failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn streams_video_frames_and_pcm_audio_from_zero_and_after_seek() {
    if !available() {
        return;
    }
    let file = TempFile::new("webm");
    generate_test_webm(&file.0);

    let cfg = StreamMediaConfig {
        video_source: file.0.to_string_lossy().into_owned(),
        audio_source: None,
        start_secs: 0.0,
        target_width: 160,
        target_height: 90,
        fps: 25.0,
        user_agent: None,
    };
    let mut session = StreamMediaSession::start(cfg).expect("start stream");

    let first = session
        .recv_frame_timeout(Duration::from_secs(3))
        .expect("initial frame");
    assert_eq!((first.width, first.height), (160, 90));
    assert_eq!(first.rgba.len(), 160 * 90 * 4);

    let mut frames = vec![first];
    let deadline = Instant::now() + Duration::from_secs(2);
    while frames.len() < 12 && Instant::now() < deadline {
        if let Some(frame) = session.recv_frame_timeout(Duration::from_millis(200)) {
            frames.push(frame);
        } else if session.is_video_eof() {
            break;
        }
    }
    assert!(
        frames.len() >= 10,
        "expected >= 10 streamed frames, got {}",
        frames.len()
    );
    assert!(
        frames.iter().any(|f| f.rgba != frames[0].rgba),
        "testsrc2 frames should change over time"
    );

    let audio_deadline = Instant::now() + Duration::from_secs(2);
    let mut audio = Vec::new();
    while Instant::now() < audio_deadline {
        audio.extend(session.drain_audio_until(0.6));
        if !audio.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!audio.is_empty(), "expected non-empty audio chunks");
    assert!(
        audio
            .iter()
            .any(|c| c.samples.iter().any(|&s| s.abs() > 0.01)),
        "expected non-silent sine audio samples"
    );
    drop(session);

    // Seek to 1.2s in a new session.
    let seek_cfg = StreamMediaConfig {
        video_source: file.0.to_string_lossy().into_owned(),
        audio_source: None,
        start_secs: 1.2,
        target_width: 160,
        target_height: 90,
        fps: 25.0,
        user_agent: None,
    };
    let start_drop = Instant::now();
    let mut seeked = StreamMediaSession::start(seek_cfg).expect("seeked stream");
    let seek_frame = seeked
        .recv_frame_timeout(Duration::from_secs(3))
        .expect("seeked frame");
    assert!(
        seek_frame.pts_secs >= 1.2 - 1e-6,
        "expected seek pts >= 1.2, got {}",
        seek_frame.pts_secs
    );
    assert_ne!(
        seek_frame.rgba, frames[0].rgba,
        "seeked frame at 1.2s must differ from frame at 0.0s"
    );
    seeked.stop();
    drop(seeked);
    assert!(
        start_drop.elapsed() < Duration::from_secs(5),
        "stop/drop must not hang"
    );
}
